//! What is on the screens now, and the keys that change it: the panel under the
//! lists of Piesne and of Biblia, a black strip in a phone's bar, and in a
//! computer's bar on the other sections. One of them is on the page at a time.

use leptos::prelude::*;
use presenter_api::bible::wall::{ClearWall, TapAsk};
use presenter_api::devices::ableton::{
    Follow, FollowSong, ReadAbleSet, ReadSongPlayed, SetAbleSet,
};
use presenter_api::stage::ClearStage;
use presenter_core::{
    AbleSetSettingsDraft, AbleSetStatusSnapshot, BibleBroadcast, StageClientSnapshot,
    StageClientStatus, StageDisplaySnapshot,
};

use crate::api::call::call;
use crate::api::ApiError;
use crate::components::icon::{icon, SCREEN};
use crate::components::slide_list_scroll::show_slide_soon;
use crate::components::stage_follow::{follow_enabled, sync_to_stage};
use crate::state::app_context::{save_baseline_to_storage, AppContext};
use crate::state::bible_console::on_air_parts;
use crate::state::operator::OperatorState;
use crate::state::phone_over;
use crate::state::song_load;
use crate::utils::clock::time_of_day;
use crate::utils::dom_attr::bool_attr;

const NOTHING: &str = "Na stene nie je nič";
const OWN_TEXT: &str = "Vlastný text";

/// "Ranné svetlo, 3 z 11"
fn place_in_song(stage: &StageDisplaySnapshot) -> Option<String> {
    stage.current_slide_id?;
    let name = stage.presentation_name.as_deref().unwrap_or("Pieseň");
    Some(match (stage.current_position, stage.total_slides) {
        (Some(at), Some(of)) => format!("{name}, {at} z {of}"),
        _ => name.to_string(),
    })
}

/// "Žalm 121:4 (KJV)"
fn place_in_bible(broadcast: &BibleBroadcast) -> String {
    broadcast.reference_label.clone().unwrap_or_else(|| {
        let passage = &broadcast.passage;
        let reference = passage.reference.to_human_readable();
        format!("{reference} ({})", passage.translation.code)
    })
}

/// The song on the wall; without one the verse.
fn what_is_on(ctx: AppContext) -> Memo<Option<String>> {
    let on_now = ctx.on_now;
    Memo::new(move |_| {
        let song = on_now
            .song
            .with(|stage| stage.as_ref().and_then(place_in_song));
        song.or_else(|| {
            on_now
                .passage
                .with(|verse| verse.as_ref().map(place_in_bible))
        })
    })
}

fn song_is_on(ctx: AppContext) -> bool {
    let song = ctx.on_now.song;
    song.with(|stage| {
        stage
            .as_ref()
            .is_some_and(|stage| stage.current_slide_id.is_some())
    })
}

/// The name of what is on, and what time it is.
#[component]
fn Tally() -> impl IntoView {
    let is_on = what_is_on(use_ctx!(AppContext));
    view! {
        <div class="tally" data-role="tally" data-live=move || bool_attr(is_on.get().is_some())>
            <span>{move || is_on.get().unwrap_or_else(|| NOTHING.to_string())}</span>
            <Clock />
        </div>
    }
}

#[component]
fn Clock() -> impl IntoView {
    let time = RwSignal::new(time_of_day());
    let clock = gloo_timers::callback::Interval::new(1_000, move || time.set(time_of_day()));
    StoredValue::new_local(clock);
    view! { <time data-role="tally-time">{time}</time> }
}

/// Piesne: the displays as they are. The page they show is drawn at their full
/// size and made smaller by the style sheet, so nothing here can look otherwise
/// (#460). It is a display of its own to the server; `preview=1` keeps it out of
/// the count (`live.rs`).
#[component]
pub fn SongNow() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    view! {
        <section class="now" data-role="stage-status" data-active=move || bool_attr(song_is_on(ctx))>
            <Tally />
            <div class="now-screen" data-role="stage-preview-frame">
                <iframe
                    data-role="stage-mirror"
                    src="/stage?preview=1"
                    title="Náhľad pódia naživo"
                    tabindex="-1"
                    aria-hidden="true"
                    scrolling="no"
                ></iframe>
                <DisplayCount />
            </div>
            <div class="now-keys">
                <AbletonKeys />
                <ClearKey />
            </div>
        </section>
    }
}

/// The verse on the wall as its words name it: "Žalm 121:4" and "SEB + NLT". A
/// slide of the preacher's own text has no reference.
fn verse_on(ctx: AppContext) -> Memo<Option<(String, String)>> {
    let verse = ctx.on_now.verse;
    Memo::new(move |_| {
        verse.with(|output| {
            let (reference, codes) = on_air_parts(output.as_ref()?);
            let is_own = reference.trim().is_empty();
            let name = if is_own { OWN_TEXT.into() } else { reference };
            Some((name, codes))
        })
    })
}

/// Biblia: the verse on the wall as it is there, with both its texts (#700).
#[component]
pub fn VerseNow() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let verse = ctx.on_now.verse;
    let small = |role: &'static str, text: &str| {
        let text = text.trim().to_string();
        (!text.is_empty()).then(|| view! { <small data-role=role>{text}</small> })
    };
    let picture = move || {
        verse.with(|on| match on {
            Some(on) => {
                let second = on.secondary_text.trim().to_string();
                let second = (!second.is_empty()).then(|| {
                    view! { <p class="other" data-role="bible-preview-second">{second}</p> }
                });
                view! {
                    <p data-role="bible-preview-text">{on.main_text.clone()}</p>
                    {small("bible-preview-ref", &on.main_reference)}
                    {second}
                }
                .into_any()
            }
            None => view! { <small>"Na stene nie je verš"</small> }.into_any(),
        })
    };
    view! {
        <section class="now" data-role="stage-status" data-active=move || bool_attr(song_is_on(ctx))>
            <VerseTally />
            <div
                class="now-screen"
                data-role="bible-preview"
                data-active=move || bool_attr(verse.with(Option::is_some))
            >
                {picture}
                <DisplayCount />
            </div>
            <div class="now-keys">
                <VerseKey />
                <ClearKey />
            </div>
        </section>
    }
}

/// Biblia names the verse that is on; the song only when there is no verse.
#[component]
fn VerseTally() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let verse = verse_on(ctx);
    let song = what_is_on(ctx);
    let is_live = move || verse.with(Option::is_some) || song_is_on(ctx);
    let name = move || {
        let verse = verse.get().map(|(name, _)| name);
        let song = || song.get().filter(|_| song_is_on(ctx));
        verse.or_else(song).unwrap_or_else(|| NOTHING.to_string())
    };
    let codes = move || verse.get().map(|(_, codes)| codes);
    view! {
        <div class="tally" data-role="tally" data-live=move || bool_attr(is_live())>
            <span data-role="console-on-air" data-active=move || bool_attr(verse.with(Option::is_some))>
                <span data-role="console-on-air-reference">{name}</span>
                " "
                <i data-role="console-on-air-codes">{codes}</i>
            </span>
            <Clock />
        </div>
    }
}

/// Only while a song is on beside the verse: the verse goes, the song stays.
#[component]
fn VerseKey() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let both = Memo::new(move |_| ctx.on_now.verse.with(Option::is_some) && song_is_on(ctx));
    let on_clear = move |_| {
        leptos::task::spawn_local(async move {
            if let Err(err) = call(ClearWall, (), TapAsk::default()).await {
                ctx.show_toast(&format!("Verš sa nezhasol: {err}"), "error");
            }
        });
    };
    view! {
        <Show when=move || both.get()>
            <button
                type="button"
                class="ws-button key-verse"
                data-role="console-clear-live"
                title="Zhasnúť verš, pieseň ostane"
                on:click=on_clear
            >
                "Len verš"
            </button>
        </Show>
    }
}

/// A phone on Biblia.
#[component]
pub fn VerseStrip() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let verse = verse_on(ctx);
    let song = what_is_on(ctx);
    let is_on = move || verse.with(Option::is_some);
    let words = move || {
        let text = ctx.on_now.verse.with(|on| {
            let text = on.as_ref()?.main_text.split_whitespace();
            Some(text.collect::<Vec<_>>().join(" "))
        });
        let song = || song.get().filter(|_| song_is_on(ctx));
        text.or_else(song).unwrap_or_else(|| NOTHING.to_string())
    };
    let place = move || match verse.get() {
        Some((name, _)) => name,
        None if song_is_on(ctx) => "Pieseň".to_string(),
        None => "Vyber verš a daj ho zobraziť".to_string(),
    };
    let codes = move || verse.get().map(|(_, codes)| codes);
    view! {
        <div class="strip" data-role="stage-status" data-active=move || bool_attr(song_is_on(ctx))>
            <div class="strip-now" data-live=move || bool_attr(is_on() || song_is_on(ctx))>
                <div class="strip-song" data-role="console-on-air" data-active=move || bool_attr(is_on())>
                    <b data-role="bible-preview-text">{words}</b>
                    <small>
                        <span data-role="console-on-air-reference">{place}</span>
                        " "
                        <span data-role="console-on-air-codes">{codes}</span>
                    </small>
                </div>
                <DisplayCount />
            </div>
            <VerseKey />
            <ClearKey />
        </div>
    }
}

/// A phone on Piesne; a tap opens the song that is on.
#[component]
pub fn StageStrip() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let is_on = what_is_on(ctx);
    let words = move || {
        let line = ctx.on_now.song.with(|stage| {
            let slide = stage.as_ref()?.current.as_ref()?;
            Some(slide.main.split_whitespace().collect::<Vec<_>>().join(" "))
        });
        let verse = || {
            ctx.on_now
                .passage
                .with(|on| Some(on.as_ref()?.passage.text.clone()))
        };
        line.filter(|line| !line.is_empty() && song_is_on(ctx))
            .or_else(verse)
            .or_else(|| is_on.get())
            .unwrap_or_else(|| NOTHING.to_string())
    };
    let place = move || {
        let place = is_on.get();
        place.unwrap_or_else(|| "Ťuknutím na slajd ho ukážeš".to_string())
    };
    view! {
        <div class="strip" data-role="stage-status" data-active=move || bool_attr(song_is_on(ctx))>
            <div class="strip-now" data-live=move || bool_attr(is_on.get().is_some())>
                <button
                    type="button"
                    class="strip-song"
                    data-role="stage-strip"
                    on:click=move |_| open_song_on_stage(ctx, op)
                >
                    <b>{words}</b>
                    <small>{place}</small>
                </button>
                <DisplayCount />
            </div>
            <ClearKey />
        </div>
    }
}

/// The song on the stage is the open one, at the slide that is on. Without
/// Sledovať it is picked like any other song.
fn open_song_on_stage(ctx: AppContext, op: OperatorState) {
    let Some(stage) = ctx.on_now.song.get_untracked() else {
        return;
    };
    let Some(song) = stage.presentation_id else {
        return;
    };
    if follow_enabled(ctx.ableset_status) {
        sync_to_stage(ctx, op, &stage, true);
        phone_over::ask_for(ctx, song);
    } else {
        ctx.follow_landing.set_value(Some(song));
        song_load::open(ctx, op, song, stage.active_entry_index);
    }
    if let Some(slide) = stage.current_slide_id {
        show_slide_soon(slide);
    }
}

fn counts(displays: &[StageClientSnapshot]) -> (usize, usize) {
    let connected = displays
        .iter()
        .filter(|display| display.status == StageClientStatus::Connected)
        .count();
    (connected, displays.len() - connected)
}

/// How many displays are connected and how many have a problem. A tap says that
/// this is how many there should be; when one of them goes, the count warns.
#[component]
pub fn DisplayCount() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let now = Memo::new(move |_| ctx.on_now.displays.with(|displays| counts(displays)));
    let one_is_gone = move || {
        let should_be = ctx.stage_monitor_baseline.get();
        should_be.is_some_and(|(connected, _)| now.get().0 < connected)
    };
    let as_it_should_be = move |_| {
        let (connected, issues) = now.get_untracked();
        ctx.stage_monitor_baseline.set(Some((connected, issues)));
        save_baseline_to_storage(connected, issues);
    };
    view! {
        <button
            type="button"
            class="displays"
            data-role="stage-monitor"
            data-alert=move || bool_attr(one_is_gone())
            data-connected=move || now.get().0.to_string()
            data-issues=move || now.get().1.to_string()
            aria-label="Pódiové obrazovky: pripojené / s problémom"
            title="Pódiové obrazovky: pripojené / s problémom"
            on:click=as_it_should_be
        >
            {icon(SCREEN)}
            <span data-role="stage-monitor-connected">{move || now.get().0.to_string()}</span>
            <span class="displays-issues" hidden=move || now.get().1 == 0>
                "/"
                <span data-role="stage-monitor-issues">{move || now.get().1.to_string()}</span>
            </span>
        </button>
    }
}

/// Neither a song nor a verse is on after it.
#[component]
pub fn ClearKey() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let on_clear = move |_| {
        leptos::task::spawn_local(async move {
            let song = call(ClearStage, (), ()).await;
            let verse = call(ClearWall, (), TapAsk::default()).await;
            match song.and(verse.map(drop)) {
                Ok(()) => ctx.show_toast("Stena vymazaná", "info"),
                Err(err) => ctx.show_toast(&format!("Stena sa nevymazala: {err}"), "error"),
            }
        });
    };
    view! {
        <button
            type="button"
            class="ws-button key-clear"
            data-role="clear-slide"
            aria-label="Vymazať stenu"
            title="Vymazať stenu"
            on:click=on_clear
        >
            "Zmazať"
        </button>
    }
}

/// Everything else of Ableton's settings stays as it is.
async fn switch_ableton(enabled: bool) -> Result<AbleSetStatusSnapshot, ApiError> {
    let now = call(ReadAbleSet, (), ()).await?;
    let ask = AbleSetSettingsDraft {
        enabled,
        host: now.host,
        osc_port: now.osc_port,
        http_port: now.http_port,
        library_name: now.library_name,
        song_prefix_length: now.song_prefix_length,
    };
    call(SetAbleSet, (), ask).await?;
    call(ReadSongPlayed, (), ()).await
}

fn say_ableton_refused(ctx: AppContext, err: &ApiError) {
    ctx.show_toast(&format!("Ovládanie z Abletonu sa nepreplo: {err}"), "error");
}

/// Ableton sends the slides; the page follows the song it plays.
#[component]
pub fn AbletonKeys() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let status = ctx.ableset_status;
    let listens = Memo::new(move |_| status.with(|s| s.as_ref().is_some_and(|s| s.enabled)));
    let follows = Memo::new(move |_| status.with(|s| s.as_ref().is_some_and(|s| s.follow_enabled)));

    let on_listen = move |_| {
        let enabled = !listens.get_untracked();
        leptos::task::spawn_local(async move {
            match switch_ableton(enabled).await {
                Ok(now) => status.set(Some(now)),
                Err(err) => say_ableton_refused(ctx, &err),
            }
        });
    };
    let on_follow = move |_| {
        let enabled = !follows.get_untracked();
        leptos::task::spawn_local(async move {
            let now = match call(FollowSong, (), Follow { enabled }).await {
                Ok(now) => now,
                Err(err) => return say_ableton_refused(ctx, &err),
            };
            let follows = now.follow_enabled;
            status.set(Some(now));
            // The operator asked, so the song opens at once, also while editing
            // (the stage alone never replaces a song being edited, #853).
            if follows {
                open_song_on_stage(ctx, op);
            }
        });
    };

    view! {
        <div class="ableton" data-role="worship-preview">
            <button
                type="button"
                class="ws-button"
                data-role="ableset-enable"
                data-state=move || if listens.get() { "on" } else { "off" }
                aria-pressed=move || bool_attr(listens.get())
                title="Slajdy prepína Ableton"
                on:click=on_listen
            >
                "Ableton"
            </button>
            <button
                type="button"
                class="ws-button"
                data-role="ableset-follow"
                data-state=move || if follows.get() { "on" } else { "off" }
                aria-pressed=move || bool_attr(follows.get())
                title="Stránka sama otvára pieseň, ktorá je na pódiu"
                on:click=on_follow
            >
                "Sledovať"
            </button>
        </div>
    }
}
