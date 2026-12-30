//! What stands over the verses: what is open, the time, and the way to take the
//! verse off the wall. Its ground is the colour of the sermon's limit (#171).

use leptos::prelude::*;
use presenter_api::pages::{NetworkMode, ReadNetwork};
use presenter_core::{PreachTimerSnapshot, TimerState};
use wstack_look::page::Menu;

use super::wall_sender::WallSender;
use super::{apply_scale, window};
use crate::api::call::call;
use crate::components::icon::{icon, CARET, DOTS_DOWN};
use crate::components::talk::role_of;
use crate::components::version_label::VersionLabel;
use crate::state::tablet::TabletContext;
use crate::state::wall_tap::TapAction;
use crate::utils::sermon_clock::{length, LimitZone};

#[component]
pub(super) fn TabletBar() -> impl IntoView {
    let ctx = use_ctx!(TabletContext);
    let sermon = Memo::new(move |_| {
        ctx.timers
            .with(|timers| timers.as_ref().map(|timers| timers.preach_timer.clone()))
    });
    let zone = move || {
        sermon
            .with(|sermon| sermon.as_ref().map_or(LimitZone::None, LimitZone::of))
            .word()
    };
    let network = RwSignal::new(None::<NetworkMode>);
    leptos::task::spawn_local(async move {
        if let Ok(answer) = call(ReadNetwork, (), ()).await {
            let _ = network.try_set(Some(answer.mode));
        }
    });

    view! {
        <header class="tablet-bar" data-role="timer-bar" data-zone=zone>
            <OpenKey />
            <div class="tablet-time">
                <Clock />
                <Sermon sermon=sermon is_old=ctx.is_cut_off />
            </div>
            <div class="tablet-keys">
                <NetworkMark network=network />
                <ClearKey />
                <More network=network />
            </div>
        </header>
    }
}

/// The name of what is open. It opens and closes the list of the others.
#[component]
fn OpenKey() -> impl IntoView {
    let ctx = use_ctx!(TabletContext);
    let (is_open, name) = (ctx.sidebar_open, ctx.current_presentation_name);
    view! {
        <h1 class="tablet-open">
            <button
                type="button"
                class="ws-button ws-quiet"
                data-role="sidebar-toggle"
                aria-expanded=move || is_open.get().to_string()
                on:click=move |_| is_open.update(|open| *open = !*open)
            >
                <span data-role="context-title">{move || name.get()}</span>
                {icon(CARET)}
            </button>
        </h1>
    }
}

fn hours_and_minutes() -> String {
    let now = js_sys::Date::new_0();
    format!("{:02}:{:02}", now.get_hours(), now.get_minutes())
}

#[component]
fn Clock() -> impl IntoView {
    let now = RwSignal::new(hours_and_minutes());
    let every_second = gloo_timers::callback::Interval::new(1_000, move || {
        let time = hours_and_minutes();
        if now.with_untracked(|shown| *shown != time) {
            now.set(time);
        }
    });
    every_second.forget();
    view! {
        <span class="tablet-clock" data-role="timer-clock">
            {move || now.get()}
        </span>
    }
}

/// How long the sermon goes on, and a word for its clock. `is_old`: nobody has
/// told of it for a while, so the time is the last one that is known.
fn sermon_words(sermon: Option<&PreachTimerSnapshot>, is_old: bool) -> (String, &'static str) {
    let Some(sermon) = sermon.filter(|sermon| sermon.state != TimerState::Idle) else {
        return ("\u{2014}".to_string(), "nebeží");
    };
    let word = match sermon.state {
        TimerState::Running if is_old => "naposledy",
        TimerState::Idle | TimerState::Running => "beží",
        TimerState::Paused => "pauza",
        TimerState::Completed => "koniec",
    };
    (length(sermon.seconds_elapsed), word)
}

#[component]
fn Sermon(sermon: Memo<Option<PreachTimerSnapshot>>, is_old: RwSignal<bool>) -> impl IntoView {
    let words =
        Memo::new(move |_| sermon.with(|sermon| sermon_words(sermon.as_ref(), is_old.get())));
    view! {
        <span class="tablet-sermon">
            <span>"Kázeň"</span>
            <b data-role="timer-elapsed">{move || words.get().0}</b>
            <span data-role="timer-state">{move || words.get().1}</span>
        </span>
    }
}

/// How the tablet reaches the server: by the network of the hall or through the
/// internet, or not at all.
#[component]
fn NetworkMark(network: RwSignal<Option<NetworkMode>>) -> impl IntoView {
    let is_cut_off = use_ctx!(TabletContext).is_cut_off;
    let mark = move || match (is_cut_off.get(), network.get()) {
        (true, _) => Some(("lost", "bez spojenia")),
        (false, Some(NetworkMode::Local)) => Some(("local", "LAN")),
        (false, Some(NetworkMode::Remote)) => Some(("remote", "WAN")),
        (false, None) => None,
    };
    view! {
        {move || mark().map(|(way, words)| view! {
            <span class="tablet-network" data-role="network-indicator" data-way=way>{words}</span>
        })}
    }
}

/// Red while a verse is on the wall: that is what it takes away.
#[component]
fn ClearKey() -> impl IntoView {
    let ctx = use_ctx!(TabletContext);
    let wall = use_ctx!(WallSender);
    let (pending, failed) = (ctx.pending_tap, ctx.failed_tap);
    let is_shown = {
        let ctx = ctx.clone();
        move || ctx.is_verse_on_wall()
    };
    view! {
        <button
            type="button"
            class="ws-button tablet-clear"
            class:is-shown=is_shown
            class:is-pending=move || pending.get() == Some(TapAction::Clear)
            class:is-failed=move || failed.get() == Some(TapAction::Clear)
            data-role="clear-bible"
            on:click=move |_| wall.tap(&ctx, TapAction::Clear)
        >
            "Zmazať"
        </button>
    }
}

/// Such a press closes the menu: on its own key, or on one that is in it.
fn is_on_a_key(event: &web_sys::MouseEvent) -> bool {
    event_target::<web_sys::Element>(event)
        .closest("button")
        .is_ok_and(|key| key.is_some())
}

/// The size of the letters, the version, and what helps when something is wrong.
#[component]
fn More(network: RwSignal<Option<NetworkMode>>) -> impl IntoView {
    let ctx = use_ctx!(TabletContext);
    // Its key covers the page while it is open (`tablet.css`), so every tap
    // beside it is one on the key and closes it.
    let shield = ctx.talk.shield;
    let scale = ctx.text_scale;
    let resize = move |event: web_sys::Event| {
        if let Ok(percent) = event_target_value(&event).parse::<u32>() {
            scale.set(percent);
            apply_scale(percent);
            ctx.persist_scale();
        }
    };
    let host = window().location().host().unwrap_or_default();
    let way = move || match network.get() {
        Some(NetworkMode::Local) => "LAN, v budove",
        Some(NetworkMode::Remote) => "WAN, cez internet",
        None => "zatiaľ nezistená",
    };
    view! {
        <Menu
            label=|| icon(DOTS_DOWN)
            called="Viac"
            button_attrs=vec![role_of("info-button")]
            attr:data-role="tablet-more"
            on:click=move |event| {
                if is_on_a_key(&event) {
                    shield.raise();
                }
            }
        >
            <div class="tablet-more" data-role="info-popover">
                <label class="ws-named">
                    <span>
                        "Veľkosť písma "
                        <b data-role="scale-value">{move || format!("{} %", scale.get())}</b>
                    </span>
                    <input
                        type="range"
                        data-role="scale-slider"
                        min="50"
                        max="200"
                        step="10"
                        prop:value=move || scale.get().to_string()
                        on:input=resize
                    />
                </label>
                <dl>
                    <dt>"Verzia"</dt>
                    <dd>
                        <VersionLabel />
                    </dd>
                    <dt>"Adresa"</dt>
                    <dd>{host}</dd>
                    <dt>"Sieť"</dt>
                    <dd>{way}</dd>
                </dl>
                <button
                    type="button"
                    class="ws-button"
                    data-role="tablet-reload"
                    on:click=move |_| {
                        shield.stay();
                        let _ = window().location().reload();
                    }
                >
                    "Načítať znova"
                </button>
            </div>
        </Menu>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sermon_that_did_not_begin_has_no_time() {
        let sermon = |state, seconds_elapsed| PreachTimerSnapshot {
            state,
            seconds_elapsed,
            limit_seconds: None,
        };
        let said = |sermon: PreachTimerSnapshot| sermon_words(Some(&sermon), false);
        assert_eq!(sermon_words(None, false), ("—".to_string(), "nebeží"));
        assert_eq!(
            said(sermon(TimerState::Idle, 0)),
            ("—".to_string(), "nebeží")
        );
        assert_eq!(
            said(sermon(TimerState::Running, 187)),
            ("3:07".to_string(), "beží")
        );
        assert_eq!(
            said(sermon(TimerState::Paused, 60)),
            ("1:00".to_string(), "pauza")
        );
    }

    #[test]
    fn a_time_nobody_tells_any_more_is_the_last_one_known() {
        let sermon = |state| PreachTimerSnapshot {
            state,
            seconds_elapsed: 187,
            limit_seconds: None,
        };
        let word = |state| sermon_words(Some(&sermon(state)), true).1;
        assert_eq!(word(TimerState::Running), "naposledy");
        assert_eq!(word(TimerState::Paused), "pauza");
        assert_eq!(word(TimerState::Idle), "nebeží");
    }
}
