//! Kniha · kapitola · od verša · do verša (#1025, owner 2.12.2026): four
//! selectors that are always on screen, filled with the previewed passage and
//! right after a show with the one on the wall, so the operator widens, moves
//! or changes a shown verse in a tap instead of retyping it. A change is a
//! `Picked` for the current input (like a row or a suggestion): it moves the
//! PREVIEW only; the wall changes on ZOBRAZIŤ. Pure half:
//! `state::bible_console_pick`.

use leptos::prelude::*;

use super::{Console, Picked};
use crate::state::app_context::AppContext;
use crate::state::bible_console_pick::{
    apply_change, book_options, chapter_options, on_air_target, selection_of, selection_target,
    selector_source, verse_options, PickChange, Selection,
};

#[component]
pub(super) fn PassageSelectors(console: Console) -> impl IntoView {
    let c = console;
    let on_air = use_ctx!(AppContext).on_now.verse;
    let wall = Memo::new(move |_| {
        on_air.with(|slide| {
            slide
                .as_ref()
                .and_then(|slide| c.structure.with(|s| on_air_target(slide, s)))
        })
    });
    let shown: Memo<Option<Selection>> = Memo::new(move |_| {
        // A prepared sermon slide is the preacher's cut, not a passage to edit.
        let preview = if c.prepared.with(Option::is_some) {
            None
        } else {
            c.target.get()
        };
        let source =
            wall.with(|wall| selector_source(c.after_show.get(), preview.as_ref(), wall.as_ref()))?;
        c.structure.with(|s| selection_of(&source, s))
    });
    let change = move |change: PickChange| {
        // A show on its way moves on from the preview when it lands (as ◀ / ▶).
        if c.showing.get_untracked() {
            return;
        }
        let target = c.structure.with_untracked(|s| {
            let next = apply_change(shown.get_untracked().as_ref(), change, s)?;
            selection_target(&next, s)
        });
        let Some(target) = target else {
            return;
        };
        c.prepared.set(None);
        c.after_show.set(false);
        c.at_end.set(false);
        c.picked.set(Some(Picked {
            input: c.input.get_untracked(),
            main: c.main.get_untracked(),
            target,
        }));
    };
    let books = Memo::new(move |_| c.structure.with(book_options));
    let chapters = Memo::new(move |_| {
        shown.with(|sel| {
            sel.as_ref()
                .map(|sel| c.structure.with(|s| chapter_options(s, &sel.code)))
                .unwrap_or_default()
        })
    });
    let starts = Memo::new(move |_| {
        shown.with(|sel| {
            sel.as_ref()
                .map(|sel| {
                    c.structure
                        .with(|s| verse_options(s, &sel.code, sel.chapter, 1))
                })
                .unwrap_or_default()
        })
    });
    let ends = Memo::new(move |_| {
        shown.with(|sel| {
            sel.as_ref()
                .map(|sel| {
                    c.structure
                        .with(|s| verse_options(s, &sel.code, sel.chapter, sel.start))
                })
                .unwrap_or_default()
        })
    });
    let empty = move || shown.with(Option::is_none);
    let code_is = move |code: &str| shown.with(|sel| sel.as_ref().is_some_and(|s| s.code == code));
    let field = move |pick: fn(&Selection) -> u16| move || shown.with(|sel| sel.as_ref().map(pick));

    view! {
        <div class="console-pick" data-role="console-pick">
            <label class="console-pick__field console-pick__field--book">
                <span class="console-pick__label">"Kniha"</span>
                <select
                    class="console-pick__select"
                    data-role="console-pick-book"
                    on:change=move |ev| {
                        change(PickChange::Book(event_target_value(&ev)));
                        show_current(&ev, shown.with_untracked(|s| s.as_ref().map(|s| s.code.clone())));
                    }
                >
                    <option value="" disabled=true prop:selected=empty>
                        "—"
                    </option>
                    <For
                        each=move || books.get()
                        key=|(code, name)| format!("{code}|{name}")
                        children=move |(code, name)| {
                            let mine = code.clone();
                            view! {
                                <option value=code prop:selected=move || code_is(&mine)>
                                    {name}
                                </option>
                            }
                        }
                    />
                </select>
            </label>
            <NumberSelect
                label="Kapitola"
                role="console-pick-chapter"
                options=chapters
                value=Signal::derive(field(|s| s.chapter))
                on_pick=Callback::new(move |n| change(PickChange::Chapter(n)))
            />
            <NumberSelect
                label="Od verša"
                role="console-pick-start"
                options=starts
                value=Signal::derive(field(|s| s.start))
                on_pick=Callback::new(move |n| change(PickChange::Start(n)))
            />
            <NumberSelect
                label="Do verša"
                role="console-pick-end"
                options=ends
                value=Signal::derive(field(|s| s.end))
                on_pick=Callback::new(move |n| change(PickChange::End(n)))
            />
        </div>
    }
}

/// A chapter or verse selector: disabled while there is no passage.
#[component]
fn NumberSelect(
    label: &'static str,
    role: &'static str,
    options: Memo<Vec<u16>>,
    value: Signal<Option<u16>>,
    on_pick: Callback<u16>,
) -> impl IntoView {
    let disabled = move || options.with(Vec::is_empty);
    view! {
        <label class="console-pick__field">
            <span class="console-pick__label">{label}</span>
            <select
                class="console-pick__select"
                data-role=role
                aria-label=label
                prop:disabled=disabled
                on:change=move |ev| {
                    if let Ok(n) = event_target_value(&ev).parse::<u16>() {
                        on_pick.run(n);
                    }
                    show_current(&ev, value.get_untracked().map(|n| n.to_string()));
                }
            >
                <option value="" disabled=true prop:selected=move || value.get().is_none()>
                    "—"
                </option>
                <For
                    each=move || options.get()
                    key=|n| *n
                    children=move |n| {
                        view! {
                            <option value=n.to_string() prop:selected=move || value.get() == Some(n)>
                                {n.to_string()}
                            </option>
                        }
                    }
                />
            </select>
        </label>
    }
}

/// After a change the select shows what the console holds: a refused change
/// (a show on its way) would otherwise leave the native control on the option
/// just tapped, and `prop:selected` re-fires only when the value changes.
fn show_current(ev: &leptos::ev::Event, value: Option<String>) {
    let select = event_target::<web_sys::HtmlSelectElement>(ev);
    select.set_value(value.as_deref().unwrap_or(""));
}
