//! "Táto bohoslužba" (#850 B2d, spec §7.4): the verses shown today, shared by
//! every device. A tap previews, only ZOBRAZIŤ sends. The list is read on
//! mount, whenever the wall changes (whoever sent it) and when the local date
//! changes. Hidden while empty and while the field has text.

use leptos::prelude::*;
use presenter_api::bible::wall::{ReadShownToday, ShownVerse};

use super::prepared::local_date_signal;
use super::stepping::aim_from;
use super::Console;
use crate::api::call::call;
use crate::state::app_context::AppContext;
use crate::state::bible_console_shown::shown_target;
use crate::utils::dom_attr::bool_attr;

#[component]
pub(super) fn ShownTodaySection(console: Console) -> impl IntoView {
    let c = console;
    let on_air = use_ctx!(AppContext).on_now.verse;
    let date = local_date_signal();
    let verses = RwSignal::new(Vec::<ShownVerse>::new());
    let asked = StoredValue::new(0u64);
    Effect::new(move |_| {
        on_air.track();
        date.track();
        let mine = asked.get_value().wrapping_add(1);
        asked.set_value(mine);
        leptos::task::spawn_local(async move {
            let answer = call(ReadShownToday, (), ()).await;
            // An older answer never replaces a newer one; `try_`: the console
            // may have unmounted while this was on its way.
            if asked.try_get_value() != Some(mine) {
                return;
            }
            match answer {
                Ok(list) => verses.set(list),
                // A reload during the read: the next page reads again.
                Err(err) if err.is_cut_off() => leptos::logging::log!("shown today: {err:?}"),
                Err(err) => leptos::logging::warn!("shown today: {err:?}"),
            }
        });
    });
    let visible = move || c.input.with(String::is_empty) && verses.with(|v| !v.is_empty());
    view! {
        <Show when=visible>
            <section data-role="console-shown">
                <header class="list-head">
                    <h2>"Táto bohoslužba"</h2>
                </header>
                <For
                    each=move || verses.get()
                    key=|verse| {
                        format!(
                            "{}:{}:{}-{}:{}",
                            verse.book_code,
                            verse.chapter,
                            verse.verse_start,
                            verse.verse_end,
                            verse.label,
                        )
                    }
                    children=move |verse| shown_row(c, verse)
                />
            </section>
        </Show>
    }
}

fn shown_row(c: Console, verse: ShownVerse) -> impl IntoView {
    let target = shown_target(&verse);
    let selected = c.is_target(&target);
    let translation = verse.translation_code;
    let ctx = use_ctx!(AppContext);
    view! {
        <button
            type="button"
            class="ws-row"
            data-role="console-shown-chip"
            data-book-code=verse.book_code
            data-chapter=verse.chapter.to_string()
            aria-pressed=move || bool_attr(selected.get())
            on:click=move |_| aim_from(c, ctx, target.clone(), &translation)
        >
            <span>{verse.label}</span>
        </button>
    }
}
