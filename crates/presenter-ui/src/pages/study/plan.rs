//! `view=plan` (#1067, owner ROZHODNUTÉ 10.12.2026): the chronological Gospels
//! in Study only — never the console, never the wall. The day list (today
//! marked) and one day: its passages in order, each under its Gospel's name
//! and reference, the text in MIL (a passage MIL lacks in the SEB, tagged), and
//! "▶ Počúvať deň", which reads the day's ranges one after another over the
//! #1051 chapter recordings. The list marks the day being read, or read last,
//! and its week, and opens at it (#1171).
//!
//! The plan comes bound from `GET /bible/study/plans/{id}` (read once per
//! page); the text through the ONE chapter read (`load_chapter`) and the
//! page's `ChapterCache`.

mod day;

use leptos::prelude::*;
use presenter_api::study::reading::ReadPlan;
use presenter_core::bible::reading_plan::{BoundPlan, PlanWeek};
use presenter_core::words::short_date;

use super::scroll::ScrollPlan;
use super::{nav, study_error, Study};
use crate::api::call::call;
use crate::state::reading_plan::{
    day_summary, find_day, next_listen_day, parse_plan_continue, parse_plan_read, play_items,
    reading_key, today_day, KEY_PLAN_CONTINUE, KEY_PLAN_READ, PLAN_ID,
};
use crate::state::session;
use crate::state::study::{StudyRoute, StudyView};

use day::PlanDayView;

#[derive(Debug, Clone, PartialEq, Eq)]
enum PlanLoad {
    Idle,
    Loading,
    Ready(BoundPlan),
    Failed(String),
}

/// The page's plan: `Copy`, a field of [`Study`].
#[derive(Clone, Copy)]
pub(super) struct PlanState {
    load: RwSignal<PlanLoad>,
    /// ☰ "Čítací plán" asked for today's day: the list gives way to it once
    /// the plan is known (and covers today).
    open_today: StoredValue<bool>,
    /// "Pokračovať ďalším dňom": a day read aloud goes on with the next
    /// (owner 10.12.2026), per browser (`KEY_PLAN_CONTINUE`), off by default.
    continue_days: RwSignal<bool>,
    /// The day whose reading aloud was started last (#1171), per browser.
    read_last: RwSignal<Option<u16>>,
}

impl PlanState {
    pub(super) fn new() -> Self {
        Self {
            load: RwSignal::new(PlanLoad::Idle),
            open_today: StoredValue::new(false),
            continue_days: RwSignal::new(parse_plan_continue(
                session::get_persistent(KEY_PLAN_CONTINUE).as_deref(),
            )),
            read_last: RwSignal::new(parse_plan_read(
                session::get_persistent(KEY_PLAN_READ).as_deref(),
                PLAN_ID,
            )),
        }
    }
}

/// Once per page: the day read aloud is kept as the one read last once it is
/// heard, whatever view is on screen while it is read.
pub(super) fn install(s: Study) {
    Effect::new(move |_| {
        let Some(day) = super::audio::plan_day(s).filter(|_| super::audio::is_heard(s)) else {
            return;
        };
        if s.plan.read_last.get_untracked() != Some(day) {
            session::set_persistent(KEY_PLAN_READ, &reading_key(PLAN_ID, day));
            s.plan.read_last.set(Some(day));
        }
    });
}

/// The day being read aloud, also while its next chapter is prepared; not one
/// whose recording failed.
fn read_now(s: Study) -> Option<u16> {
    super::audio::plan_day(s).filter(|_| !super::audio::has_failed(s))
}

/// Where the reader is in the plan: the day being read aloud, else read last.
fn here(s: Study) -> Option<u16> {
    read_now(s).or_else(|| s.plan.read_last.get())
}

/// The switch turned on or off: kept for this browser.
fn set_continue_days(s: Study, on: bool) {
    session::set_persistent(KEY_PLAN_CONTINUE, if on { "1" } else { "0" });
    s.plan.continue_days.set(on);
}

/// The day `day` read aloud ended (#1067, owner 10.12.2026: "chcel by som mat
/// moznost aktivovat aj citanie automaticky na dalsi den"). With the switch on
/// the plan's next day is read from its first range — the element was unlocked
/// and the fade routed by the tap that started the first day, so no new tap is
/// needed. The page goes to that day (as ▶ does) only while the ended day is
/// the view on screen with no sheet over it: a reader opened by a verse hold,
/// a menu or a sheet is not pulled away (the bar reads on).
/// `false` = nothing goes on (switch off, the plan's last day, nothing of the
/// next day can be read aloud).
pub(super) fn continue_after(s: Study, day: u16) -> bool {
    let enabled = s.plan.continue_days.get_untracked();
    let next = s.plan.load.with_untracked(|load| {
        let PlanLoad::Ready(plan) = load else {
            return None;
        };
        let next = next_listen_day(plan, day, enabled)?;
        let found = find_day(plan, next)?;
        Some((
            reading_key(&plan.id, next),
            next,
            play_items(&found.passages),
        ))
    });
    let Some((key, next, items)) = next else {
        return false;
    };
    let Ok(items) = super::passages::listenable(s, &items, "") else {
        return false;
    };
    // Only the bare day: a sheet or the ☰ menu open over it stays open (a
    // move would close it under the reader's finger).
    let on_day = s.route.with_untracked(|route| {
        route.sheet.is_none() && route.view == StudyView::Plan { day: Some(day) }
    });
    if on_day {
        open(s, Some(next));
    }
    super::audio::play_day(s, key, items, Some(next))
}

/// Today in the phone's own time zone.
fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

/// The day on the route: `None` = the list.
fn route_day(s: Study) -> Option<u16> {
    s.route.with(|route| match route.view {
        StudyView::Plan { day } => day,
        _ => None,
    })
}

/// Opens a day (or the list) as a new place; the reader's translation rides
/// along, so Biblia returns to it.
fn open(s: Study, day: Option<u16>) {
    let translation = s.route.with_untracked(|route| route.translation.clone());
    nav::go(s, StudyRoute::plan(translation, day), ScrollPlan::Keep);
}

/// ☰ "Čítací plán": today's day while the plan covers today, else the list.
pub(super) fn open_from_menu(s: Study) {
    s.plan.open_today.set_value(true);
    open(s, None);
    land_on_today(s);
}

/// The list replaced by today's day, once, when the menu asked for it.
fn land_on_today(s: Study) {
    let day = s.plan.load.with_untracked(|load| match load {
        PlanLoad::Ready(plan) => Some(today_day(plan, today())),
        _ => None,
    });
    let Some(day) = day else {
        return;
    };
    s.plan.open_today.set_value(false);
    // Only while the list is still on screen: the reader may have left it
    // (Biblia, Back) before the plan answered.
    let on_list = s.route.with_untracked(|route| {
        route.sheet.is_none() && route.view == StudyView::Plan { day: None }
    });
    if let (Some(day), true) = (day, on_list) {
        let translation = s.route.with_untracked(|route| route.translation.clone());
        nav::replace(s, StudyRoute::plan(translation, Some(day)));
    }
}

fn load(s: Study) {
    s.plan.load.set(PlanLoad::Loading);
    leptos::task::spawn_local(async move {
        let answer = call(ReadPlan, PLAN_ID.to_string(), ()).await;
        s.plan.load.set(match answer {
            Ok(bound) => PlanLoad::Ready(bound),
            Err(err) => PlanLoad::Failed(study_error(&err)),
        });
        if s.plan.open_today.get_value() {
            land_on_today(s);
        }
    });
}

/// The whole view: the list or a day, both from the one plan read.
#[component]
pub(super) fn PlanView(s: Study) -> impl IntoView {
    if s.plan
        .load
        .with_untracked(|load| matches!(load, PlanLoad::Idle | PlanLoad::Failed(_)))
    {
        load(s);
    }
    let day = Memo::new(move |_| route_day(s));
    let scroller = NodeRef::<leptos::html::Main>::new();
    let state = move || {
        s.plan.load.with(|load| match load {
            PlanLoad::Idle | PlanLoad::Loading => "loading",
            PlanLoad::Failed(_) => "error",
            PlanLoad::Ready(_) => "ready",
        })
    };
    let ready = Memo::new(move |_| {
        s.plan.load.with(|load| match load {
            PlanLoad::Ready(plan) => Some(plan.clone()),
            _ => None,
        })
    });
    // Another day starts at its top; the list where the reader is in the plan.
    let is_list = Memo::new(move |_| ready.with(Option::is_some) && day.get().is_none());
    Effect::new(move |_| {
        day.get();
        if let Some(main) = scroller.get_untracked() {
            main.set_scroll_top(0);
        }
        if is_list.get() {
            request_animation_frame(move || show_here(scroller));
        }
    });
    let failure = move || {
        s.plan.load.with(|load| match load {
            PlanLoad::Failed(message) => Some(message.clone()),
            _ => None,
        })
    };
    view! {
        <main
            class="study-plan"
            data-role="study-plan"
            data-state=state
            node_ref=scroller
            // The reader's own scrolling pauses the follow of the passage read.
            on:wheel=move |_| super::audio::touched(s)
            on:pointerdown=move |_| super::audio::touched(s)
        >
            {move || {
                failure()
                    .map(|message| {
                        view! {
                            <div class="study-error" role="alert" data-role="plan-error">
                                <p>{message}</p>
                                <button
                                    type="button"
                                    class="ws-button"
                                    data-role="plan-retry"
                                    on:click=move |_| load(s)
                                >
                                    "Skúsiť znova"
                                </button>
                            </div>
                        }
                    })
            }}
            {move || match (ready.get(), day.get()) {
                (Some(plan), Some(number)) => {
                    view! { <PlanDayView s=s plan=plan number=number /> }.into_any()
                }
                (Some(plan), None) => view! { <DayList s=s plan=plan /> }.into_any(),
                (None, _) => {
                    view! { <p class="study-plan__note">"Načítavam plán čítania…"</p> }.into_any()
                }
            }}
        </main>
    }
}

/// The list scrolled to the day the reader is at, else to today's; at its top
/// when it marks neither.
fn show_here(scroller: NodeRef<leptos::html::Main>) {
    let Some(main) = scroller.try_get_untracked().flatten() else {
        return;
    };
    let marked = ["data-here", "data-today"].iter().find_map(|mark| {
        let selector = format!("[data-role=\"plan-day-open\"][{mark}]");
        main.query_selector(&selector).ok().flatten()
    });
    if let Some(row) = marked {
        let options = web_sys::ScrollIntoViewOptions::new();
        options.set_block(web_sys::ScrollLogicalPosition::Center);
        row.scroll_into_view_with_scroll_into_view_options(&options);
    }
}

/// The weeks of the plan with their days; a plan without weeks is one group.
fn groups(plan: &BoundPlan) -> Vec<(Option<PlanWeek>, u16, u16)> {
    if plan.weeks.is_empty() {
        return vec![(None, 1, u16::MAX)];
    }
    plan.weeks
        .iter()
        .map(|week| (Some(week.clone()), week.first_day, week.last_day))
        .collect()
}

fn day_rows(s: Study, plan: &BoundPlan, today: Option<u16>, first: u16, last: u16) -> AnyView {
    plan.days
        .iter()
        .filter(|day| (first..=last).contains(&day.day))
        .map(|day| {
            let number = day.day;
            let is_today = today == Some(number);
            let mark = move || (here(s) == Some(number)).then(|| read_now(s).is_some());
            view! {
                <button
                    type="button"
                    class="study-plan__day"
                    data-role="plan-day-open"
                    data-day=number
                    data-today=is_today.then_some("true")
                    data-here=move || mark().map(|read| if read { "now" } else { "last" })
                    aria-current=is_today.then_some("date")
                    on:click=move |_| open(s, Some(number))
                >
                    <span class="study-plan__day-title">
                        {format!("Deň {number}")}
                        <small>{short_date(day.date)}</small>
                        {is_today.then(|| view! { <em>"Dnes"</em> })}
                        {move || {
                            mark()
                                .map(|read| {
                                    let words = if read { "Číta sa" } else { "Naposledy" };
                                    view! { <em class="study-plan__here">{words}</em> }
                                })
                        }}
                    </span>
                    <span class="study-plan__day-refs">{day_summary(day)}</span>
                </button>
            }
        })
        .collect_view()
        .into_any()
}

#[component]
fn DayList(s: Study, plan: BoundPlan) -> impl IntoView {
    let today = today_day(&plan, today());
    let sections = groups(&plan)
        .into_iter()
        .map(|(week, first, last)| {
            let is_here = Memo::new(move |_| here(s).is_some_and(|day| (first..=last).contains(&day)));
            let heading = week.map(|week| {
                view! {
                    <h2 class="study-plan__week-title">
                        {format!("Týždeň {}", week.week)}
                        <small>{week.speaker}</small>
                        {move || is_here.get().then(|| view! { <em class="study-plan__here">"Tu si"</em> })}
                    </h2>
                    <p class="study-plan__topic">{week.topic}</p>
                }
            });
            view! {
                <section
                    class="study-plan__week"
                    data-role="plan-week"
                    data-here=move || is_here.get().then_some("true")
                >
                    {heading}
                    {day_rows(s, &plan, today, first, last)}
                </section>
            }
        })
        .collect_view();
    view! {
        <div class="study-plan__list" data-role="plan-days">
            <h1 class="study-plan__title">{plan.title.clone()}</h1>
            {today
                .map(|number| {
                    view! {
                        <button
                            type="button"
                            class="ws-button ws-main study-plan__today"
                            data-role="plan-today"
                            on:click=move |_| open(s, Some(number))
                        >
                            {format!("Dnešné čítanie · deň {number}")}
                        </button>
                    }
                })}
            {sections}
        </div>
    }
}
