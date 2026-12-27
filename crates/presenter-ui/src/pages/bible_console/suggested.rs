//! "Návrhy AI" (#852 C4, spec §7.4; #1043 mockup v1 approved 6.12.2026): the
//! verses heard from the mics as a HISTORY, newest first, shared by every
//! device (`AppContext::bible_suggestions`, fed by `LiveEvent::BibleSuggestions`
//! and re-read on every connect). Each card shows who said it (hosť /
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

use super::{Console, Picked, Preview};
use crate::api::call::call;
use crate::state::bible_console_step::rebase;
use crate::state::bible_console_suggested::{suggestion_key, suggestion_target, NUMBERING_NOTE};
use crate::state::bible_console_tips::{
    ago_label, demand_line, heard_text, operator_id, source_chip, split_recent,
};
use crate::state::AppContext;
use gloo_timers::callback::Interval;

/// How often the cards' "pred N min" and the 30-min fold are re-read.
const CLOCK_MS: u32 = 15_000;

#[component]
pub(super) fn SuggestedSection(console: Console) -> impl IntoView {
    let c = console;
    let ctx = use_ctx!(AppContext);
    let items = ctx.bible_suggestions;
    let demand = ctx.transcription_demand;
    let me = StoredValue::new(operator_id());
    let tips_on = Memo::new(move |_| demand.with(|d| d.tips_on(&me.get_value())));
    let now_ms = RwSignal::new(js_sys::Date::now());
    run_clock(now_ms);
    let split = Memo::new(move |_| items.with(|list| split_recent(list, now_ms.get())));
    let older_count = move || split.with(|(_, older)| older.len());
    let line = move || demand.with(|d| demand_line(d, &me.get_value()));
    view! {
        <section
            class="console-suggested"
            data-role="console-suggested"
            data-tips=move || if tips_on.get() { "on" } else { "off" }
        >
            <div class="console-suggested__head">
                <h3 class="console-suggested__heading">"Návrhy AI"</h3>
                <Show when=move || tips_on.get() && items.with(|i| !i.is_empty())>
                    <span class="console-suggested__count" data-role="console-suggested-count">
                        {move || items.with(Vec::len)}
                    </span>
                </Show>
                <TipsSwitch tips_on=tips_on me=me/>
            </div>
            <p class="console-suggested__explain" data-role="console-ai-tips-line">{line}</p>
            <Show when=move || tips_on.get()>
                <For
                    each=move || split.get().0
                    key=suggestion_key
                    children=move |item| suggestion_card(c, item, now_ms)
                />
                <Show when=move || { older_count() > 0 }>
                    <details class="console-suggested__older" data-role="console-suggested-older">
                        <summary>{move || format!("Staršie návrhy ({})", older_count())}</summary>
                        <For
                            each=move || split.get().1
                            key=suggestion_key
                            children=move |item| suggestion_card(c, item, now_ms)
                        />
                    </details>
                </Show>
            </Show>
        </section>
    }
}

/// This operator's switch: one `ui-toggle` whose look is its state. A write
/// answers the server's view (it decided on it); a refusal toasts and the
/// switch stays as the server has it.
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
        let ctx = ctx.clone();
        leptos::task::spawn_local(async move {
            match call(SwitchTips, (), switch).await {
                Ok(view) => ctx.transcription_demand.set(view),
                Err(err) => {
                    ctx.show_toast(&format!("AI tipy sa nepodarilo prepnúť: {err}"), "error")
                }
            }
            let _ = saving.try_set(false);
        });
    };
    view! {
        <button
            type="button"
            class="ui-toggle console-suggested__switch"
            data-role="console-ai-tips"
            data-state=move || if tips_on.get() { "on" } else { "off" }
            aria-pressed=move || if tips_on.get() { "true" } else { "false" }
            aria-busy=move || if saving.get() { "true" } else { "false" }
            on:click=on_click
        >
            {move || if tips_on.get() { "AI tipy: zapnuté" } else { "AI tipy: vypnuté" }}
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

fn suggestion_card(c: Console, item: SuggestionDto, now_ms: RwSignal<f64>) -> impl IntoView {
    let target = suggestion_target(&item);
    let code = target.book.code.clone();
    let segment = target.segment;
    let selected = Memo::new(move |_| {
        c.prepared.with(Option::is_none)
            && c.target.with(|now| {
                now.as_ref()
                    .is_some_and(|now| now.book.code == code && now.segment == segment)
            })
    });
    let on_tap = tap_previews(c, &item);
    let confidence = format!("{:?}", item.confidence).to_lowercase();
    let shown = item.already_shown;
    let numbering = item.numbering_may_differ;
    let (chip, source) = source_chip(&item);
    let detected_ms = item.detected_at.timestamp_millis() as f64;
    let ago = move || ago_label(detected_ms, now_ms.get());
    let text = item.text.clone();
    let has_text = !text.is_empty();
    view! {
        <button
            type="button"
            class="console-row console-suggestion"
            class:console-suggestion--shown=shown
            data-role="console-suggestion"
            data-book-code=item.book_code.clone()
            data-chapter=item.chapter.to_string()
            data-confidence=confidence
            data-already-shown=if shown { "true" } else { "false" }
            aria-pressed=move || if selected.get() { "true" } else { "false" }
            on:click=on_tap
        >
            <span class="console-suggestion__top">
                <span class="console-row__label">{item.label.clone()}</span>
                <span
                    class="console-suggestion__source"
                    data-role="console-suggestion-source"
                    data-source=source
                >
                    {chip}
                </span>
                <span class="console-suggestion__when" data-role="console-suggestion-when">
                    {ago}
                </span>
                <Show when=move || shown>
                    <span class="console-suggestion__mark">"už bolo na stene"</span>
                </Show>
            </span>
            <Show when=move || has_text>
                <span class="console-suggestion__text" data-role="console-suggestion-text">
                    {text.clone()}
                </span>
            </Show>
            <small class="console-row__detail" data-role="console-suggestion-heard">
                {heard_text(&item)}
            </small>
            <Show when=move || numbering>
                <small class="console-suggestion__note" data-role="console-suggestion-numbering">
                    {NUMBERING_NOTE}
                </small>
            </Show>
        </button>
    }
}

/// A tap PREVIEWS the card's passage (a `Picked` for the current input, in
/// the card's translation); nothing is ever sent from a card.
fn tap_previews(c: Console, item: &SuggestionDto) -> impl Fn(leptos::ev::MouseEvent) + 'static {
    let target = suggestion_target(item);
    let translation = item.translation_code.clone();
    let label = item.label.clone();
    let ctx = use_ctx!(AppContext);
    move |_| {
        // A show on its way moves on from the preview when it lands (as ◀ / ▶).
        if c.showing.get_untracked() {
            return;
        }
        // The browser's main translation lacks this verse: say why, keep the
        // preview. In the label's own translation, or while books load, it stands.
        let foreign = c
            .main
            .with_untracked(|main| main.as_ref().is_some_and(|main| *main != translation));
        if foreign && c.structure.with_untracked(|s| rebase(&target, s)).is_none() {
            ctx.show_toast(&format!("Tento preklad verš {label} nemá"), "error");
            return;
        }
        c.prepared.set(None);
        c.after_show.set(false);
        c.at_end.set(false);
        c.picked.set(Some(Picked {
            input: c.input.get_untracked(),
            main: Some(translation.clone()),
            target: target.clone(),
        }));
        let key = c.target_key.get_untracked();
        c.preview.update(|p| {
            if let Preview::Ready {
                key: loaded, index, ..
            } = p
            {
                if key.as_deref() == Some(loaded.as_str()) {
                    *index = 0;
                }
            }
        });
    }
}
