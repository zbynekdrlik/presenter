//! One day of the reading plan (#1067): ← all days, ◀ ▶ the day before and
//! after, "▶ Počúvať deň", then every passage under its heading (the Gospel's
//! name + reference as the plan names it, a tag when it is read in another
//! translation than the plan's), its verses below. The list, its verse mark,
//! tap, hold and read-aloud are the shared `passages.rs` (#1070: a bookmark
//! folder reads the same way).
//!
//! Settle marker: `plan-day[data-day][data-state=loading|ready|error]` once
//! every chapter the day needs answered.

use leptos::prelude::*;
use presenter_core::bible::reading_plan::BoundPlan;

use super::super::passages::{
    follow_reading, listenable, ListCopy, ListenButton, PassageList, Texts,
};
use super::super::Study;
use super::{open, set_continue_days};
use crate::state::reading_plan::{day_title, find_day, play_items, step_day, week_of, PlayItem};

/// The plan day's roles (`plan-…`) and words.
const COPY: ListCopy = ListCopy {
    prefix: "plan",
    listen: "\u{25B6} Počúvať deň",
    nothing: "Tento deň sa nedá čítať nahlas",
};

/// `<plan>:<day>`: names the day being read aloud.
pub(super) fn reading_key(plan: &BoundPlan, number: u16) -> String {
    format!("{}:{number}", plan.id)
}

/// ‹ Všetky dni · ◀ ▶ (the day before / after, if the plan has it).
#[component]
fn DayBar(s: Study, previous: Option<u16>, next: Option<u16>) -> impl IntoView {
    view! {
        <nav class="study-plan__bar">
            <button type="button" class="study-plan__nav" data-role="plan-all-days" on:click=move |_| open(s, None)>
                "\u{2039} Všetky dni"
            </button>
            <span class="study-plan__grow"></span>
            <button
                type="button"
                class="study-plan__nav"
                data-role="plan-day-prev"
                aria-label="Predchádzajúci deň"
                disabled=previous.is_none()
                on:click=move |_| open(s, previous)
            >
                "\u{25C0}"
            </button>
            <button
                type="button"
                class="study-plan__nav"
                data-role="plan-day-next"
                aria-label="Nasledujúci deň"
                disabled=next.is_none()
                on:click=move |_| open(s, next)
            >
                "\u{25B6}"
            </button>
        </nav>
    }
}

/// "Pokračovať ďalším dňom" under "▶ Počúvať deň" (owner 10.12.2026): on =
/// the day read aloud goes on with the next one; per browser, off by default.
/// Off like the listen button while nothing of the day can be read aloud (no
/// dead control).
#[component]
fn ContinueSwitch(s: Study, items: Vec<PlayItem>) -> impl IntoView {
    let items = StoredValue::new(items);
    let blocked = move || items.with_value(|items| listenable(s, items, "").is_err());
    view! {
        <label class="study-listen__toggle study-plan__continue">
            <input
                type="checkbox"
                data-role="plan-continue"
                disabled=blocked
                prop:checked=move || s.plan.continue_days.get()
                on:change=move |ev| set_continue_days(s, event_target_checked(&ev))
            />
            <span>"Pokračovať ďalším dňom"</span>
        </label>
    }
}

#[component]
pub(super) fn PlanDayView(s: Study, plan: BoundPlan, number: u16) -> impl IntoView {
    let Some(day) = find_day(&plan, number).cloned() else {
        return view! {
            <p class="study-plan__note" data-role="plan-day-missing">
                "Taký deň plán nemá."
            </p>
            <button type="button" class="study-button" data-role="plan-all-days" on:click=move |_| open(s, None)>
                "Všetky dni"
            </button>
        }
        .into_any();
    };
    let texts = Texts::load(s, &day.passages);
    let state = texts.state;
    let week =
        week_of(&plan, number).map(|week| format!("Týždeň {} · {}", week.week, week.speaker));
    let key = reading_key(&plan, number);
    let view_ref = NodeRef::<leptos::html::Div>::new();
    follow_reading(s, COPY, key.clone(), view_ref);
    let title = day_title(&day);
    let items = play_items(&day.passages);
    view! {
        <div class="study-plan__day-view" data-role="plan-day" data-day=number data-state=state node_ref=view_ref>
            <DayBar s=s previous=step_day(&plan, number, -1) next=step_day(&plan, number, 1) />
            <h1 class="study-plan__title" data-role="plan-day-title">{title}</h1>
            {week.map(|text| view! { <p class="study-plan__week-topic">{text}</p> })}
            <ListenButton s=s copy=COPY key=key.clone() items=items.clone() plan_day=number />
            <ContinueSwitch s=s items=items.clone() />
            {move || {
                (state.get() == "error")
                    .then(|| {
                        view! {
                            <div class="study-error" role="alert">
                                <p>"Text sa nepodarilo načítať."</p>
                                <button type="button" class="study-button" data-role="plan-day-retry" on:click=move |_| texts.retry(s)>
                                    "Skúsiť znova"
                                </button>
                            </div>
                        }
                    })
            }}
            <PassageList
                s=s
                copy=COPY
                key=key
                passages=day.passages
                items=items
                texts=texts
                home=Some(plan.translation.clone())
                plan_day=number
            />
        </div>
    }
    .into_any()
}
