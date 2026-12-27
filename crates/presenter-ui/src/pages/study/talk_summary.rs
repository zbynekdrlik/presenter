//! `view=zhrnutie` (#1080, owner 14.12.2026: the points, verses and meaning
//! of a preached YouTube talk as Slovak text, before a service): a field for
//! the video's link + the list of earlier summaries; `view=zhrnutie&id=N` =
//! one summary — its meaning, then every point with its time in the video
//! (a link that opens YouTube there), its main sentence, a Slovak summary and
//! its verses, each of which opens the reader on that place.
//!
//! The summary is made on the server (captions, else the transcript of the
//! audio → one AI call) and takes a minute or more (a video without captions
//! a few), so the page reads a running one again every 3 s. Off at a
//! site without paid AI (PP): the list says so and the field is disabled.
//! Settle markers `talk-summaries[data-state]`, `talk-summary[data-status]`.

use leptos::prelude::*;
use presenter_api::study::talks::{ListTalks, ReadTalk, StartTalk};
use presenter_core::bible::reading_plan::BoundPassage;
use presenter_core::talk_summary::{
    clock, time_link, SummaryPoint, SummaryStatus, TalkSummary, TalkSummaryList,
    TalkSummaryRequest, TranscriptSource,
};

use super::scroll::ScrollPlan;
use super::{nav, study_error, Study};
use crate::api::call::call;
use crate::api::ApiError;
use crate::state::study::StudyRoute;

/// A running summary is read again this often.
const POLL_MS: u32 = 3_000;
/// This many failed re-reads in a row show the error.
const POLL_ERRORS: u32 = 5;

fn open(s: Study, id: Option<i64>) {
    let translation = s.route.with_untracked(|route| route.translation.clone());
    nav::go(s, StudyRoute::summary(translation, id), ScrollPlan::Top);
}

/// ☰ "Zhrnutie videa": the list with the field.
pub(super) fn open_from_menu(s: Study) {
    open(s, None);
}

/// A verse the server bound: the reader on that place, the verses marked.
fn open_verse(s: Study, verse: &BoundPassage) {
    let (Some(translation), Some(book), Some(first)) = (
        verse.translation.as_deref(),
        verse.book_code.as_deref(),
        verse.chapters.first(),
    ) else {
        return;
    };
    nav::go(
        s,
        StudyRoute::reader(translation, book, first.chapter)
            .with_verses(Some((first.verse_start, first.verse_end))),
        ScrollPlan::Verse(first.verse_start),
    );
}

fn status_text(summary: &TalkSummary) -> String {
    match summary.status {
        SummaryStatus::Running => "Pripravujem…".to_string(),
        SummaryStatus::Ready => "Hotové".to_string(),
        SummaryStatus::Failed => "Nepodarilo sa".to_string(),
    }
}

fn heading(summary: &TalkSummary) -> String {
    summary.title.clone().unwrap_or_else(|| summary.url.clone())
}

/// The created time as `14.12. 16:05` (the server's RFC 3339).
fn when(summary: &TalkSummary) -> String {
    chrono::DateTime::parse_from_rfc3339(&summary.created_at)
        .map(|at| {
            at.with_timezone(&chrono::Local)
                .format("%-d.%-m. %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// The whole view: the list (with the field) or one summary.
#[component]
pub(super) fn TalkSummaryView(s: Study, id: Option<i64>) -> impl IntoView {
    view! {
        <main class="study-talk" data-role="study-talk">
            {match id {
                Some(id) => view! { <SummaryDetail s=s id=id /> }.into_any(),
                None => view! { <SummaryList s=s /> }.into_any(),
            }}
        </main>
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ListLoad {
    Loading,
    Ready(TalkSummaryList),
    Failed(String),
}

#[component]
fn SummaryList(s: Study) -> impl IntoView {
    let load = RwSignal::new(ListLoad::Loading);
    leptos::task::spawn_local(async move {
        let next = match call(ListTalks, (), ()).await {
            Ok(list) => ListLoad::Ready(list),
            Err(err) => ListLoad::Failed(study_error(&err)),
        };
        let _ = load.try_set(next);
    });
    let state = move || {
        load.try_with(|load| match load {
            ListLoad::Loading => "loading",
            ListLoad::Ready(_) => "ready",
            ListLoad::Failed(_) => "error",
        })
        .unwrap_or("loading")
    };
    let enabled = Memo::new(move |_| {
        load.try_with(|l| matches!(l, ListLoad::Ready(list) if list.enabled))
            .unwrap_or(false)
    });
    let off = move || {
        load.try_with(|l| matches!(l, ListLoad::Ready(list) if !list.enabled))
            .unwrap_or(false)
    };
    let rows = move || match load.try_get() {
        Some(ListLoad::Ready(list)) => list.summaries,
        _ => Vec::new(),
    };
    view! {
        <section class="study-talk__list" data-role="talk-summaries" data-state=state>
            <h2 class="study-talk__title">"Zhrnutie videa"</h2>
            <p class="study-talk__lead">
                "Body, verše a zmysel kázne z YouTube po slovensky, každý bod s časom vo videu."
            </p>
            {move || off().then(|| view! {
                <p class="study-talk__note" data-role="talk-off">{OFF_TEXT}</p>
            })}
            <StartForm s=s enabled=enabled />
            {move || load.try_with(|l| match l {
                ListLoad::Failed(message) => Some(view! {
                    <p class="study-talk__error" role="alert" data-role="talk-list-error">
                        {message.clone()}
                    </p>
                }),
                _ => None,
            }).flatten()}
            <ul class="study-talk__rows">
                <For each=rows key=|row| (row.id, row.status, row.title.clone()) let:row>
                    <SummaryRow s=s row=row />
                </For>
            </ul>
        </section>
    }
}

/// The server's sentence for a site that does not run summaries.
const OFF_TEXT: &str = "Zhrnutie videa tu nie je zapnuté (platená AI, zapína ju len správca).";

#[component]
fn SummaryRow(s: Study, row: TalkSummary) -> impl IntoView {
    let id = row.id;
    let status = row.status.as_str();
    view! {
        <li>
            <button
                type="button"
                class="study-talk__row"
                data-role="talk-summary-row"
                data-id=id
                data-status=status
                on:click=move |_| open(s, Some(id))
            >
                <span class="study-talk__row-title">{heading(&row)}</span>
                <span class="study-talk__row-meta">
                    {format!("{} · {}", when(&row), status_text(&row))}
                </span>
            </button>
        </li>
    }
}

#[component]
fn StartForm(s: Study, enabled: Memo<bool>) -> impl IntoView {
    let url = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let submit = move || {
        let link = url.get_untracked().trim().to_string();
        if link.is_empty() || busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        leptos::task::spawn_local(async move {
            // A started summary moves the page on: this form is left as it
            // is (a write here would run its effects while the list is
            // being replaced). Only a refusal is written back.
            match call(
                StartTalk,
                (),
                TalkSummaryRequest {
                    url: link,
                    again: false,
                },
            )
            .await
            {
                Ok(summary) => open(s, Some(summary.id)),
                Err(err) => {
                    let _ = error.try_set(Some(study_error(&err)));
                    let _ = busy.try_set(false);
                }
            }
        });
    };
    view! {
        <form
            class="study-talk__form"
            data-role="talk-form"
            novalidate=true
            on:submit=move |event| {
                event.prevent_default();
                submit();
            }
        >
            <input
                class="study-talk__input"
                data-role="talk-url"
                type="text"
                inputmode="url"
                autocomplete="off"
                autocapitalize="off"
                spellcheck="false"
                placeholder="Odkaz na video z YouTube"
                aria-label="Odkaz na video z YouTube"
                prop:value=move || url.try_get().unwrap_or_default()
                disabled=move || !enabled.try_get().unwrap_or(false)
                on:input=move |event| url.set(event_target_value(&event))
            />
            <button
                type="submit"
                class="study-button study-talk__go"
                data-role="talk-start"
                disabled=move || {
                    !enabled.try_get().unwrap_or(false)
                        || busy.try_get().unwrap_or(true)
                        || url.try_with(|u| u.trim().is_empty()).unwrap_or(true)
                }
            >
                {move || if busy.try_get().unwrap_or(false) { "Posielam…" } else { "Zhrnúť" }}
            </button>
            {move || error.try_get().flatten().map(|message| view! {
                <p class="study-talk__error" role="alert" data-role="talk-error">{message}</p>
            })}
        </form>
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum OneLoad {
    Loading,
    Ready(TalkSummary),
    Failed(String),
}

/// Reads summary `id`, again every [`POLL_MS`] while it runs and the view is
/// on screen (the signal is gone once the view is left). A failed re-read of
/// a running summary keeps what is shown and asks again — a blip of the
/// network or the tunnel must not stop the page while the server works on —
/// and only [`POLL_ERRORS`] failures in a row show the error.
fn read(load: RwSignal<OneLoad>, id: i64, errors: u32) {
    leptos::task::spawn_local(async move {
        let answer = call(ReadTalk, id, ()).await;
        let polling = load
            .try_with_untracked(|shown| is_running(shown))
            .unwrap_or(false);
        let (next, errors) = match answer {
            Ok(summary) => (Some(OneLoad::Ready(summary)), 0),
            Err(_) if polling && errors + 1 < POLL_ERRORS => (None, errors + 1),
            Err(ApiError::Status(404, _) | ApiError::Refused(404, _)) => (
                Some(OneLoad::Failed("Také zhrnutie tu nie je.".to_string())),
                0,
            ),
            Err(err) => (Some(OneLoad::Failed(study_error(&err))), 0),
        };
        if let Some(next) = next {
            if load.try_set(next).is_some() {
                return;
            }
        }
        if !load.try_with_untracked(is_running).unwrap_or(false) {
            return;
        }
        gloo_timers::future::TimeoutFuture::new(POLL_MS).await;
        if load.try_get_untracked().is_some() {
            read(load, id, errors);
        }
    });
}

fn is_running(load: &OneLoad) -> bool {
    matches!(load, OneLoad::Ready(summary) if summary.status == SummaryStatus::Running)
}

#[component]
fn SummaryDetail(s: Study, id: i64) -> impl IntoView {
    let load = RwSignal::new(OneLoad::Loading);
    read(load, id, 0);
    let status = move || {
        load.try_with(|load| match load {
            OneLoad::Loading => "loading",
            OneLoad::Failed(_) => "error",
            OneLoad::Ready(summary) => summary.status.as_str(),
        })
        .unwrap_or("loading")
    };
    view! {
        <article class="study-talk__one" data-role="talk-summary" data-id=id data-status=status>
            <button
                type="button"
                class="study-talk__back"
                data-role="talk-back"
                on:click=move |_| open(s, None)
            >
                "\u{2039} Všetky zhrnutia"
            </button>
            {move || match load.try_get().unwrap_or(OneLoad::Loading) {
                OneLoad::Loading => view! {
                    <p class="study-talk__note">"Načítavam…"</p>
                }.into_any(),
                OneLoad::Failed(message) => view! {
                    <p class="study-talk__error" role="alert" data-role="talk-load-error">{message}</p>
                }.into_any(),
                OneLoad::Ready(summary) => view! { <SummaryBodyView s=s summary=summary /> }.into_any(),
            }}
        </article>
    }
}

#[component]
fn SummaryBodyView(s: Study, summary: TalkSummary) -> impl IntoView {
    let video = summary.video_id.clone();
    let title = heading(&summary);
    let state = match summary.status {
        SummaryStatus::Running => view! {
            <p class="study-talk__note" data-role="talk-running">
                "Pripravujem zhrnutie — titulky a AI to robia minútu či dve (video bez titulkov treba najprv prepísať, to trvá pár minút). Stránka sa obnoví sama."
            </p>
        }
        .into_any(),
        SummaryStatus::Failed => view! {
            <p class="study-talk__error" role="alert" data-role="talk-failed">
                {summary.error.clone().unwrap_or_default()}
            </p>
        }
        .into_any(),
        SummaryStatus::Ready => ().into_any(),
    };
    let body = summary.body.clone().unwrap_or_default();
    let length = summary
        .duration_s
        .map(|d| format!(" · {}", clock(d)))
        .unwrap_or_default();
    view! {
        <h2 class="study-talk__title" data-role="talk-title">{title}</h2>
        <p class="study-talk__meta">
            <a
                class="study-talk__video"
                data-role="talk-video"
                href=time_link(&video, 0)
                target="_blank"
                rel="noopener"
            >
                "Otvoriť video"
            </a>
            {length}
            {(body.source == TranscriptSource::Audio).then(|| view! {
                <span class="study-talk__source" data-role="talk-source">
                    " · z prepisu zvuku (video nemá titulky)"
                </span>
            })}
        </p>
        {state}
        {(!body.meaning_sk.is_empty()).then(|| view! {
            <section class="study-talk__meaning" data-role="talk-meaning">
                <h3>"Zmysel"</h3>
                <p>{body.meaning_sk.clone()}</p>
            </section>
        })}
        <ol class="study-talk__points">
            {body.points.into_iter().map(|point| {
                let video = video.clone();
                view! { <PointView s=s point=point video=video /> }
            }).collect_view()}
        </ol>
        <AgainButton s=s summary=summary />
    }
}

#[component]
fn PointView(s: Study, point: SummaryPoint, video: String) -> impl IntoView {
    view! {
        <li class="study-talk__point" data-role="talk-point">
            <a
                class="study-talk__time"
                data-role="talk-time"
                href=time_link(&video, point.start_s)
                target="_blank"
                rel="noopener"
            >
                {format!("\u{25B6} {}", clock(point.start_s))}
            </a>
            <h3 class="study-talk__point-title">{point.title.clone()}</h3>
            {(!point.key_sentence.is_empty()).then(|| view! {
                <blockquote class="study-talk__quote" lang="en">{point.key_sentence.clone()}</blockquote>
            })}
            <p class="study-talk__summary">{point.summary_sk.clone()}</p>
            <div class="study-talk__verses">
                {point.verses.into_iter().map(|verse| view! { <VerseChip s=s verse=verse /> }).collect_view()}
            </div>
        </li>
    }
}

#[component]
fn VerseChip(s: Study, verse: BoundPassage) -> impl IntoView {
    if verse.translation.is_none() {
        return view! {
            <span class="study-talk__verse study-talk__verse--text" data-role="talk-verse-text">
                {verse.label}
            </span>
        }
        .into_any();
    }
    let label = verse.label.clone();
    view! {
        <button
            type="button"
            class="study-talk__verse"
            data-role="talk-verse"
            on:click=move |_| open_verse(s, &verse)
        >
            {label}
        </button>
    }
    .into_any()
}

/// "Znova": a new summary of the same video (a failed one, or a ready one the
/// pastor wants made again).
#[component]
fn AgainButton(s: Study, summary: TalkSummary) -> impl IntoView {
    if summary.status == SummaryStatus::Running {
        return ().into_any();
    }
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let url = summary.url.clone();
    let again = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        let url = url.clone();
        leptos::task::spawn_local(async move {
            match call(StartTalk, (), TalkSummaryRequest { url, again: true }).await {
                Ok(made) => open(s, Some(made.id)),
                Err(err) => {
                    let _ = error.try_set(Some(study_error(&err)));
                    let _ = busy.try_set(false);
                }
            }
        });
    };
    view! {
        <div class="study-talk__again">
            <button
                type="button"
                class="study-button"
                data-role="talk-again"
                disabled=move || busy.try_get().unwrap_or(true)
                on:click=again
            >
                "Zhrnúť znova"
            </button>
            {move || error.try_get().flatten().map(|message| view! {
                <p class="study-talk__error" role="alert" data-role="talk-again-error">{message}</p>
            })}
        </div>
    }
    .into_any()
}
