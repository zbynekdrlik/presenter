//! The sermon list (spec §7.6): upcoming and older sermons, a new one, delete.

use chrono::NaiveDate;
use leptos::prelude::*;
use presenter_api::bible::sermons::{
    self as contract, AddSermon, DeleteSermon, ListSermons, ReadIdentity, Sermons,
};
use presenter_core::words::short_date;
use presenter_core::BiblePresentationId;

use super::add_to_sermon::set_active;
use super::scroll::ScrollPlan;
use super::sermon_state::open_anew;
use super::{nav, snapshot_translation, Study, NOT_READ};
use crate::api::call::call;
use crate::components::icon::{self, icon};
use crate::state::sermon_list::{count_text, only_mine, split_sermons};
use crate::state::study::StudyRoute;

#[derive(Clone)]
enum Loaded {
    Waiting,
    Ready(Sermons),
    Failed(String),
}

fn fetch(list: RwSignal<Loaded>) {
    leptos::task::spawn_local(async move {
        list.set(match call(ListSermons, (), ()).await {
            Ok(answer) => Loaded::Ready(answer),
            Err(err) => Loaded::Failed(err.told(NOT_READ)),
        });
    });
}

fn open_sermon(s: Study, id: BiblePresentationId) {
    open_anew(s, id);
    let translation = s.route.with_untracked(|route| route.translation.clone());
    nav::go(s, StudyRoute::sermon(translation, id), ScrollPlan::Top);
}

fn delete_sermon(s: Study, list: RwSignal<Loaded>, sermon: &contract::SermonRow) {
    let question = format!("Zmazať kázeň „{}“?", sermon.title);
    let id = sermon.id;
    s.talk.ask(question, "Zmazať", move || {
        leptos::task::spawn_local(async move {
            match call(DeleteSermon, id, ()).await {
                Ok(()) => {
                    if s.active_sermon.get_untracked() == Some(id) {
                        set_active(s, None);
                    }
                    s.tell("Kázeň je zmazaná".to_string());
                    fetch(list);
                }
                Err(err) => s.failed("Kázeň sa nepodarilo zmazať", &err),
            }
        });
    });
}

#[component]
fn SermonRow(s: Study, sermon: contract::SermonRow, list: RwSignal<Loaded>) -> impl IntoView {
    let id = sermon.id;
    let for_delete = sermon.clone();
    let active = move || s.active_sermon.get() == Some(id);
    let detail = match &sermon.author_email {
        Some(author) => format!(
            "{} · {author}",
            count_text(sermon.place_count, sermon.slide_count)
        ),
        None => count_text(sermon.place_count, sermon.slide_count),
    };
    view! {
        <div
            class="sermon-row"
            data-role="sermon-row"
            data-sermon-id=id.to_string()
            data-date=sermon.service_date.to_string()
            data-active=move || if active() { "true" } else { "false" }
        >
            <button
                type="button"
                class="sermon-row__open"
                data-role="sermon-open"
                on:click=move |_| open_sermon(s, id)
            >
                <span class="sermon-row__date">{short_date(sermon.service_date)}</span>
                <span class="sermon-row__title">{sermon.title.clone()}</span>
                <span class="sermon-row__detail">{detail}</span>
            </button>
            <button
                type="button"
                class="ws-button ws-icon"
                data-role="sermon-delete"
                aria-label="Zmazať kázeň"
                on:click=move |_| delete_sermon(s, list, &for_delete)
            >
                {icon(icon::BIN)}
            </button>
        </div>
    }
}

#[component]
fn NewSermon(s: Study, answer: Sermons) -> impl IntoView {
    let date_text = RwSignal::new(answer.default_service_date.to_string());
    let title = RwSignal::new(String::new());
    let default_title =
        presenter_core::bible::sermon::default_sermon_title(answer.default_service_date);
    let hint = default_title.clone();
    let sending = RwSignal::new(false);
    let create = move || {
        if sending.get_untracked() {
            return;
        }
        sending.set(true);
        let date = date_text.get_untracked().parse::<NaiveDate>().ok();
        let typed = title.get_untracked();
        leptos::task::spawn_local(async move {
            let typed = Some(typed.trim().to_string()).filter(|text| !text.is_empty());
            // A date the preacher moved must not keep the default's date in its title.
            let name =
                typed.or_else(|| date.map(presenter_core::bible::sermon::default_sermon_title));
            let reading = s.route.with_untracked(|route| route.translation.clone());
            let default_translation = reading.as_deref().and_then(snapshot_translation);
            let sermon = contract::NewSermon {
                title: name,
                service_date: date,
                default_translation: default_translation.map(str::to_string),
                secondary_translation: None,
            };
            match call(AddSermon, (), sermon).await {
                Ok(sermon) => {
                    set_active(s, Some(sermon.id));
                    open_sermon(s, sermon.id);
                }
                Err(err) => {
                    sending.set(false);
                    s.failed("Kázeň sa nepodarilo vytvoriť", &err);
                }
            }
        });
    };
    view! {
        <form
            class="study-form"
            data-role="sermon-new"
            on:submit=move |ev| {
                ev.prevent_default();
                create();
            }
        >
            <label class="ws-named">
                "Dátum"
                <input
                    class="ws-field study-input"
                    data-role="sermon-new-date"
                    type="date"
                    prop:value=move || date_text.get()
                    on:input=move |ev| date_text.set(event_target_value(&ev))
                />
            </label>
            <label class="ws-named">
                "Názov"
                <input
                    class="ws-field study-input"
                    data-role="sermon-new-title"
                    type="text"
                    placeholder=hint
                    prop:value=move || title.get()
                    on:input=move |ev| title.set(event_target_value(&ev))
                />
            </label>
            <button
                type="submit"
                class="ws-button ws-main"
                data-role="sermon-new-create"
            >
                "Vytvoriť"
            </button>
        </form>
    }
}

#[component]
fn Section(
    s: Study,
    title: &'static str,
    role: &'static str,
    rows: Vec<contract::SermonRow>,
    list: RwSignal<Loaded>,
) -> impl IntoView {
    (!rows.is_empty()).then(|| {
        view! {
            <section class="sermon-section" data-role=role>
                <h2 class="sermon-section__title">{title}</h2>
                {rows
                    .into_iter()
                    .map(|sermon| view! { <SermonRow s=s sermon=sermon list=list /> })
                    .collect_view()}
            </section>
        }
    })
}

#[component]
pub(super) fn SermonListView(s: Study) -> impl IntoView {
    let list = RwSignal::new(Loaded::Waiting);
    let creating = RwSignal::new(false);
    let mine = RwSignal::new(false);
    let email = RwSignal::new(None);
    leptos::task::spawn_local(async move {
        // Without the identity, "Moje" just is not offered.
        let identity = call(ReadIdentity, (), ()).await;
        email.set(identity.ok().and_then(|identity| identity.email));
    });
    let known_email = move || email.get();
    Effect::new(move |_| {
        s.retry.track();
        fetch(list);
    });
    let state = move || {
        list.with(|loaded| match loaded {
            Loaded::Waiting => "loading",
            Loaded::Ready(_) => "ready",
            Loaded::Failed(_) => "error",
        })
    };
    let body = move || match list.get() {
        Loaded::Waiting => ().into_any(),
        Loaded::Failed(message) => view! {
            <div class="study-error" data-role="sermon-list-error" role="alert">
                <p>{message}</p>
                <button
                    type="button"
                    class="ws-button"
                    data-role="study-retry"
                    on:click=move |_| s.retry.update(|n| *n = n.wrapping_add(1))
                >
                    "Skúsiť znova"
                </button>
            </div>
        }
        .into_any(),
        Loaded::Ready(answer) => {
            let rows = match known_email().filter(|_| mine.get()) {
                Some(address) => only_mine(&answer.sermons, &address),
                None => answer.sermons.clone(),
            };
            let (upcoming, older) = split_sermons(&rows, answer.today);
            let empty = upcoming.is_empty() && older.is_empty();
            view! {
                {creating.get().then(|| view! { <NewSermon s=s answer=answer.clone() /> })}
                {empty
                    .then(|| {
                        view! {
                            <p class="study-empty" data-role="sermon-list-empty">
                                "Zatiaľ žiadne kázne"
                            </p>
                        }
                    })}
                <Section s=s title="Najbližšie" role="sermons-upcoming" rows=upcoming list=list />
                <Section s=s title="Staršie" role="sermons-older" rows=older list=list />
            }
            .into_any()
        }
    };
    view! {
        <main class="study-scroll">
            <section class="sermon-list" data-role="sermon-list" data-state=state>
                <div class="sermon-list__head">
                    <button
                        type="button"
                        class="ws-button"
                        data-role="sermon-new-open"
                        on:click=move |_| creating.update(|open| *open = !*open)
                    >
                        {icon(icon::PLUS)}
                        <span>"Nová kázeň"</span>
                    </button>
                    {move || {
                        known_email()
                            .map(|_| {
                                view! {
                                    <button
                                        type="button"
                                        class="ws-button"
                                        data-role="sermons-mine"
                                        aria-pressed=move || if mine.get() { "true" } else { "false" }
                                        on:click=move |_| mine.update(|on| *on = !*on)
                                    >
                                        "Moje"
                                    </button>
                                }
                            })
                    }}
                </div>
                {body}
            </section>
        </main>
    }
}
