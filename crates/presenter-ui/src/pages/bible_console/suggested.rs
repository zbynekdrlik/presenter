//! "Návrhy AI" (#852 C4, spec §7.4; #1043 mockup v1 approved 6.12.2026): the
//! verses heard from the mics as a HISTORY, newest first, shared by every
//! device (`OnNow::suggestions`). Each card shows who said it (hosť /
//! tlmočník / kazateľ), when, the first lines of the passage in the main
//! translation and what was heard; cards heard more than 30 min ago fold
//! under "Staršie návrhy". A tap only PREVIEWS in the console's main
//! translation; only ZOBRAZIŤ sends to the wall — nothing is ever shown by
//! itself, and a card has no send button of its own (owner: preview first).
//!
//! The "AI tipy" switch belongs to this operator (this browser's id), default
//! OFF, and the server turns every switch off at midnight. Off = the list is
//! gone and one quiet line says nothing is transcribed for this operator and
//! whether the transcription runs for somebody else. The section stays on
//! screen even without cards: it carries the switch.

use leptos::prelude::*;
use presenter_api::bible::wall::SwitchTips;
use presenter_core::listen::ai_tips::AiTipsSwitch;
use presenter_core::listen::detect::suggestions::SuggestionDto;

use super::stepping::aim_from;
use super::Console;
use crate::api::call::call;
use crate::state::app_context::AppContext;
use crate::state::bible_console_suggested::{suggestion_key, suggestion_target, NUMBERING_NOTE};
use crate::state::bible_console_tips::{
    ago_label, demand_line, operator_id, source_chip, split_recent, SWITCH_COST,
};
use crate::utils::dom_attr::bool_attr;
use gloo_timers::callback::Interval;

/// How often the cards' "pred N min" and the 30-min fold are re-read.
const CLOCK_MS: u32 = 15_000;

#[component]
pub(super) fn SuggestedSection(console: Console) -> impl IntoView {
    let c = console;
    let ctx = use_ctx!(AppContext);
    let items = ctx.on_now.suggestions;
    let demand = ctx.on_now.transcript_for;
    let me = StoredValue::new(operator_id());
    let tips_on = Memo::new(move |_| demand.with(|d| d.tips_on(&me.get_value())));
    let now_ms = RwSignal::new(js_sys::Date::now());
    run_clock(now_ms);
    let split = Memo::new(move |_| items.with(|list| split_recent(list, now_ms.get())));
    let older_count = move || split.with(|(_, older)| older.len());
    let line = move || demand.with(|d| demand_line(d, &me.get_value()));
    // Also while something is typed: that is when the hint helps (the owner, #1024).
    view! {
        <section
            data-role="console-suggested"
            data-tips=move || if tips_on.get() { "on" } else { "off" }
        >
            <header class="list-head">
                <h2>
                    "Počuté z mikrofónov"
                    <Show when=move || tips_on.get() && items.with(|i| !i.is_empty())>
                        " "
                        <span data-role="console-suggested-count">
                            {move || items.with(Vec::len)}
                        </span>
                    </Show>
                </h2>
                <TipsSwitch tips_on=tips_on me=me />
            </header>
            <p class="verse-status" data-role="console-ai-tips-line">{line}</p>
            <Show when=move || tips_on.get()>
                <For
                    each=move || split.get().0
                    key=suggestion_key
                    children=move |item| suggestion_row(c, item, now_ms)
                />
                <Show when=move || { older_count() > 0 }>
                    <details class="verse-older" data-role="console-suggested-older">
                        <summary>{move || format!("Staršie návrhy ({})", older_count())}</summary>
                        <For
                            each=move || split.get().1
                            key=suggestion_key
                            children=move |item| suggestion_row(c, item, now_ms)
                        />
                    </details>
                </Show>
            </Show>
        </section>
    }
}

/// This operator's switch. It moves when the server says so; a refusal toasts
/// and the switch stays.
#[component]
fn TipsSwitch(tips_on: Memo<bool>, me: StoredValue<String>) -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let saving = RwSignal::new(false);
    let on_click = move |_| {
        if saving.get_untracked() {
            return;
        }
        saving.set(true);
        let switch = AiTipsSwitch {
            operator_id: me.get_value(),
            enabled: !tips_on.get_untracked(),
        };
        leptos::task::spawn_local(async move {
            if let Err(err) = call(SwitchTips, (), switch).await {
                ctx.talk
                    .bad(format!("AI tipy sa nepodarilo prepnúť: {err}"));
            }
            let _ = saving.try_set(false);
        });
    };
    view! {
        <button
            type="button"
            class="verse-tips"
            data-role="console-ai-tips"
            data-state=move || if tips_on.get() { "on" } else { "off" }
            aria-pressed=move || bool_attr(tips_on.get())
            aria-busy=move || bool_attr(saving.get())
            title=SWITCH_COST
            on:click=on_click
        >
            "AI tipy"
        </button>
    }
}

/// Keep `clock` at the client time, refreshed while the section lives.
fn run_clock(clock: RwSignal<f64>) {
    let tick = Interval::new(CLOCK_MS, move || {
        let _ = clock.try_set(js_sys::Date::now());
    });
    let tick = StoredValue::new_local(Some(tick));
    on_cleanup(move || {
        if let Some(tick) = tick.try_update_value(Option::take).flatten() {
            tick.cancel();
        }
    });
}

/// Which verse, when it was heard, its text to check it by (the owner, #1043),
/// who said it and in what words. A tap only makes it ready.
fn suggestion_row(c: Console, item: SuggestionDto, now_ms: RwSignal<f64>) -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let target = suggestion_target(&item);
    let selected = c.is_target(&target);
    let translation = item.translation_code.clone();
    let confidence = format!("{:?}", item.confidence).to_lowercase();
    let (who, source) = source_chip(&item);
    let detected_ms = item.detected_at.timestamp_millis() as f64;
    let ago = move || ago_label(detected_ms, now_ms.get());
    let text = Some(item.text.clone()).filter(|text| !text.is_empty());
    let text = text.map(|text| {
        view! { <span class="heard-text" data-role="console-suggestion-text">{text}</span> }
    });
    let was_shown = item.already_shown.then(|| {
        view! { <span class="was-shown">"už bolo na stene"</span> }
    });
    let numbering = item.numbering_may_differ.then(|| {
        view! {
            <span class="why" data-role="console-suggestion-numbering">{NUMBERING_NOTE}</span>
        }
    });
    view! {
        <button
            type="button"
            class="ws-row two heard"
            data-role="console-suggestion"
            data-book-code=item.book_code.clone()
            data-chapter=item.chapter.to_string()
            data-confidence=confidence
            data-already-shown=bool_attr(item.already_shown)
            aria-pressed=move || bool_attr(selected.get())
            on:click=move |_| aim_from(c, ctx, target.clone(), &translation)
        >
            <span>
                <b data-role="console-row-label">{item.label.clone()}</b>
                {was_shown}
                {text}
                <span class="why">
                    <span data-role="console-suggestion-source" data-source=source>{who}</span>
                    ": "
                    <em data-role="console-suggestion-heard">{format!("„{}“", item.heard)}</em>
                </span>
                {numbering}
            </span>
            <i data-role="console-suggestion-when">{ago}</i>
        </button>
    }
}
