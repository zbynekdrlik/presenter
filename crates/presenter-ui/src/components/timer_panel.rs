//! The section Časovače: the countdown to the beginning and the sermon's timer,
//! each on black as the screens show it, with its keys and its field under it.

use leptos::prelude::*;
use presenter_api::timers::CommandTimers;
use presenter_core::{TimerCommand, TimerState};
use wasm_bindgen::JsCast;

use crate::api::call::call;
use crate::components::icon::{icon, OUTSIDE, TWO};
use crate::state::app_context::AppContext;
use crate::utils::clipboard::copy_to_clipboard;
use crate::utils::sermon_clock::{length, LimitZone};

/// Operator-facing label of the preach timer state (#875 H3).
pub fn timer_state_label(state: TimerState) -> &'static str {
    match state {
        TimerState::Idle => "Pripravené",
        TimerState::Running => "Beží",
        TimerState::Paused => "Pozastavené",
        TimerState::Completed => "Skončené",
    }
}

fn send(ctx: AppContext, command: TimerCommand) {
    leptos::task::spawn_local(async move {
        if let Err(err) = call(CommandTimers, (), command).await {
            ctx.show_toast(&format!("Časovač sa nezmenil: {err}"), "error");
        }
    });
}

#[component]
pub fn TimerPanel() -> impl IntoView {
    view! {
        <div class="timers" data-role="timer-cards">
            <Countdown />
            <Sermon />
        </div>
    }
}

/// The page the stream opens for the countdown.
const OVERLAY: &str = "/stream/timer";

#[component]
fn Countdown() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let countdown = move || ctx.on_now.timers_overview().map(|t| t.countdown_to_start);
    let shift = move |offset_minutes| {
        send(ctx, TimerCommand::AdjustCountdownTarget { offset_minutes });
    };
    let copy_address = move |_| {
        let origin = crate::utils::window::window().location().origin();
        let url = format!("{}{OVERLAY}", origin.unwrap_or_default());
        if copy_to_clipboard(&url) {
            ctx.show_toast("Adresa časovača skopírovaná", "success");
        } else {
            ctx.show_toast(&format!("Nepodarilo sa skopírovať. Adresa: {url}"), "error");
        }
    };
    view! {
        <section class="timer" data-role="timer-countdown">
            <header class="timer-head">
                <h2>"Odpočet"</h2>
            </header>
            <div class="timer-face">
                <p id="countdown-value">
                    {move || {
                        countdown()
                            .map(|c| presenter_core::format_countdown(c.seconds_remaining))
                            .unwrap_or_else(|| "0:00".to_string())
                    }}
                </p>
                <small id="countdown-target">
                    {move || {
                        countdown()
                            .map(|c| format!("Začiatok {}", without_whole_minute(&c.target_local)))
                            .unwrap_or_default()
                    }}
                </small>
            </div>
            <div class="timer-keys">
                <button type="button" class="ws-button" data-role="countdown-offset-minus"
                    on:click=move |_| shift(-5)>"−5 min"</button>
                <button type="button" class="ws-button" data-role="countdown-offset-plus"
                    on:click=move |_| shift(5)>"+5 min"</button>
            </div>
            <div class="timer-set">
                <TypedTime
                    role="countdown-target-input"
                    caption="Začiatok bohoslužby"
                    placeholder="HH:MM"
                    hint=view! {
                        "Napíš čas začiatku a stlač Enter, odpočet sa spustí sám. "
                        <code>"18"</code>" je 18:00, "
                        <code>"830"</code>" je 8:30, "
                        <code>"1915"</code>" je 19:15."
                    }.into_any()
                    refusal="Taký čas nie je. Napíš napríklad 18:30."
                    read=|text| {
                        parse_time_input(text)
                            .map(|(hours, minutes)| TimerCommand::SetCountdownTargetLocal { hours, minutes })
                    }
                />
            </div>
            <div class="timer-links">
                <a class="ws-button ws-quiet" data-role="timer-overlay-open"
                    href=OVERLAY target="_blank" rel="noopener">
                    {icon(OUTSIDE)}
                    <span>"Otvoriť časovač pre stream"</span>
                </a>
                <button type="button" class="ws-button ws-quiet" data-role="timer-overlay-copy"
                    on:click=copy_address>
                    {icon(TWO)}
                    <span>"Kopírovať adresu časovača"</span>
                </button>
            </div>
        </section>
    }
}

#[component]
fn Sermon() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let sermon = move || ctx.on_now.timers_overview().map(|t| t.preach_timer);
    let state = Memo::new(move |_| sermon().map_or(TimerState::Idle, |s| s.state));
    let runs = move || state.get() == TimerState::Running;
    let zone = Memo::new(move |_| sermon().as_ref().map_or(LimitZone::None, LimitZone::of));
    let key = move |command: TimerCommand| move |_| send(ctx, command.clone());
    view! {
        <section class="timer" data-role="timer-preach" data-zone=move || zone.get().word()>
            <header class="timer-head">
                <h2>"Kázeň"</h2>
                <span class="timer-state" id="preach-state" data-running=move || runs().to_string()>
                    {move || timer_state_label(state.get())}
                </span>
            </header>
            <div class="timer-face">
                <p id="preach-value">
                    {move || length(sermon().map_or(0, |s| s.seconds_elapsed))}
                </p>
                <small id="preach-limit">
                    {move || {
                        let Some((elapsed, limit)) = sermon()
                            .and_then(|s| s.limit_seconds.map(|limit| (s.seconds_elapsed, limit as i64)))
                        else {
                            return "Bez limitu".to_string();
                        };
                        match elapsed - limit {
                            over if over > 0 => {
                                format!("Limit: {}, nad limitom {}", length(limit), length(over))
                            }
                            _ => format!("Limit: {}", length(limit)),
                        }
                    }}
                </small>
            </div>
            <div class="timer-keys">
                <button type="button" class="ws-button" class:go=move || !runs()
                    data-command="start_preach" data-role="preach-start"
                    on:click=key(TimerCommand::StartPreach)>"Spustiť"</button>
                <button type="button" class="ws-button" class:go=runs
                    data-command="pause_preach" data-role="preach-pause"
                    on:click=key(TimerCommand::PausePreach)>"Pozastaviť"</button>
                <button type="button" class="ws-button"
                    data-command="reset_preach" data-role="preach-reset"
                    on:click=key(TimerCommand::ResetPreach)>"Vynulovať"</button>
            </div>
            <div class="timer-set">
                <TypedTime
                    role="preach-limit-input"
                    caption="Limit kázne"
                    placeholder="minúty"
                    hint=view! {
                        "Napíš minúty a stlač Enter. "
                        <code>"45"</code>" je 45 minút, "
                        <code>"1:30"</code>" je hodina a pol."
                    }.into_any()
                    refusal="Taký limit nie je. Napíš napríklad 45."
                    read=|text| {
                        parse_limit_input(text).map(|seconds| TimerCommand::SetPreachLimit { seconds })
                    }
                />
                <button type="button" class="ws-button" data-role="preach-limit-clear"
                    on:click=key(TimerCommand::ClearPreachLimit)>"Zrušiť limit"</button>
            </div>
        </section>
    }
}

/// A field for a time: what is written in it goes to the server with Enter, and
/// when the field is left. A text that is no time is said under it.
#[component]
fn TypedTime(
    role: &'static str,
    caption: &'static str,
    placeholder: &'static str,
    hint: AnyView,
    refusal: &'static str,
    read: fn(&str) -> Option<TimerCommand>,
) -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    // Written since it was last sent.
    let waits = StoredValue::new(false);
    let refused = RwSignal::new(false);
    let give = move |target: Option<web_sys::EventTarget>| {
        let field = target.and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok());
        let Some(text) = field.map(|field| field.value()) else {
            return;
        };
        waits.set_value(false);
        let command = read(&text);
        refused.set(command.is_none() && !text.trim().is_empty());
        if let Some(command) = command {
            send(ctx, command);
        }
    };
    let hint_id = format!("{role}-hint");
    view! {
        <label class="timer-field">
            <span>{caption}</span>
            <input
                type="text"
                class="ws-field"
                inputmode="numeric"
                autocomplete="off"
                placeholder=placeholder
                data-role=role
                aria-describedby=hint_id.clone()
                aria-invalid=move || refused.get().to_string()
                on:input=move |_| {
                    waits.set_value(true);
                    refused.set(false);
                }
                on:keydown=move |ev| {
                    if ev.key() == "Enter" {
                        give(ev.target());
                    }
                }
                on:blur=move |ev| {
                    if waits.get_value() {
                        give(ev.target());
                    }
                }
            />
        </label>
        <p class="timer-hint" id=hint_id>
            <span hidden=move || refused.get()>{hint}</span>
            <strong hidden=move || !refused.get()>{refusal}</strong>
        </p>
    }
}

/// "10:00:00" as people say it, "10:00".
fn without_whole_minute(time: &str) -> &str {
    match time.strip_suffix(":00") {
        Some(short) if short.contains(':') => short,
        _ => time,
    }
}

/// Parse a time-of-day input written by the operator.
///
/// Accepted forms (alarm-clock convention):
/// - `"18"`        → 18:00 (1–2 digits = hour-of-day, minutes = 0)
/// - `"8"`         → 08:00
/// - `"830"`       → 08:30 (3 digits = H:MM)
/// - `"1915"`      → 19:15 (4 digits = HH:MM)
/// - `"18:30"`     → 18:30 (with colon)
/// - `"8:05"`      → 08:05
///
/// Returns `None` for invalid input. Hours must be 0–23, minutes 0–59.
fn parse_time_input(input: &str) -> Option<(u32, u32)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Form with explicit colon: "H:MM" or "HH:MM"
    if let Some((h_str, m_str)) = trimmed.split_once(':') {
        let h: u32 = h_str.trim().parse().ok()?;
        let m: u32 = m_str.trim().parse().ok()?;
        if h > 23 || m > 59 {
            return None;
        }
        return Some((h, m));
    }

    // Compact digit-only form: "H", "HH", "HMM", "HHMM"
    if !trimmed.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (h, m) = match trimmed.len() {
        1 | 2 => (trimmed.parse::<u32>().ok()?, 0),
        3 => (
            trimmed[..1].parse::<u32>().ok()?,
            trimmed[1..].parse::<u32>().ok()?,
        ),
        4 => (
            trimmed[..2].parse::<u32>().ok()?,
            trimmed[2..].parse::<u32>().ok()?,
        ),
        _ => return None,
    };
    if h > 23 || m > 59 {
        return None;
    }
    Some((h, m))
}

/// Parse a duration input written by the operator for the preach limit.
///
/// Accepted forms:
/// - `"5"`     → 300 seconds (bare number = minutes)
/// - `"45"`    → 2700 seconds
/// - `"1:30"`  → 5400 seconds (hours:minutes)
/// - `"1:00"`  → 3600 seconds
///
/// Note: single numbers mean MINUTES here (not hour-of-day like
/// `parse_time_input`), because preach-limit is a duration, not a
/// wall-clock time.
///
/// Returns `None` for invalid input. Minutes must be 0–59.
fn parse_limit_input(input: &str) -> Option<u64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some((h_str, m_str)) = trimmed.split_once(':') {
        let h: u64 = h_str.trim().parse().ok()?;
        let m: u64 = m_str.trim().parse().ok()?;
        if m > 59 {
            return None;
        }
        return Some(h * 3600 + m * 60);
    }

    // Bare number = minutes.
    let mins: u64 = trimmed.parse().ok()?;
    Some(mins * 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_timer_state_has_a_distinct_slovak_label() {
        let states = [
            TimerState::Idle,
            TimerState::Running,
            TimerState::Paused,
            TimerState::Completed,
        ];
        let labels: std::collections::HashSet<_> =
            states.into_iter().map(timer_state_label).collect();
        assert_eq!(labels.len(), states.len());
        assert_eq!(timer_state_label(TimerState::Running), "Beží");
        assert!(!labels.contains("Idle"));
    }

    #[test]
    fn a_beginning_on_the_minute_is_said_without_seconds() {
        assert_eq!(without_whole_minute("10:00:00"), "10:00");
        assert_eq!(without_whole_minute("00:00:00"), "00:00");
        assert_eq!(without_whole_minute("10:00:07"), "10:00:07");
        assert_eq!(without_whole_minute("10:00"), "10:00");
    }

    #[test]
    fn parse_time_input_single_digit_hour() {
        assert_eq!(parse_time_input("8"), Some((8, 0)));
        assert_eq!(parse_time_input("0"), Some((0, 0)));
    }

    #[test]
    fn parse_time_input_two_digit_hour() {
        assert_eq!(parse_time_input("18"), Some((18, 0)));
        assert_eq!(parse_time_input("23"), Some((23, 0)));
        assert_eq!(parse_time_input("08"), Some((8, 0)));
    }

    #[test]
    fn parse_time_input_three_digit_compact() {
        // 3-digit form: H + MM
        assert_eq!(parse_time_input("830"), Some((8, 30)));
        assert_eq!(parse_time_input("905"), Some((9, 5)));
        assert_eq!(parse_time_input("100"), Some((1, 0)));
    }

    #[test]
    fn parse_time_input_four_digit_compact() {
        // 4-digit form: HH + MM
        assert_eq!(parse_time_input("1915"), Some((19, 15)));
        assert_eq!(parse_time_input("1830"), Some((18, 30)));
        assert_eq!(parse_time_input("0800"), Some((8, 0)));
        assert_eq!(parse_time_input("2359"), Some((23, 59)));
    }

    #[test]
    fn parse_time_input_with_colon() {
        assert_eq!(parse_time_input("18:30"), Some((18, 30)));
        assert_eq!(parse_time_input("8:05"), Some((8, 5)));
        assert_eq!(parse_time_input("0:00"), Some((0, 0)));
    }

    #[test]
    fn parse_time_input_rejects_invalid() {
        assert_eq!(parse_time_input(""), None);
        assert_eq!(parse_time_input("   "), None);
        assert_eq!(parse_time_input("abc"), None);
        assert_eq!(parse_time_input("25"), None); // hour > 23
        assert_eq!(parse_time_input("24:00"), None);
        assert_eq!(parse_time_input("1860"), None); // 18:60 invalid minutes
        assert_eq!(parse_time_input("12:60"), None);
        assert_eq!(parse_time_input("99999"), None); // 5 digits
        assert_eq!(parse_time_input("18:"), None);
        assert_eq!(parse_time_input("18:ab"), None);
    }

    #[test]
    fn parse_time_input_trims_whitespace() {
        assert_eq!(parse_time_input("  18  "), Some((18, 0)));
        assert_eq!(parse_time_input(" 1915 "), Some((19, 15)));
    }

    #[test]
    fn parse_limit_input_bare_number_is_minutes() {
        assert_eq!(parse_limit_input("5"), Some(300));
        assert_eq!(parse_limit_input("45"), Some(2700));
        assert_eq!(parse_limit_input("0"), Some(0));
        // Not capped at 59 because bare number is minutes, not minutes-of-hour.
        assert_eq!(parse_limit_input("90"), Some(5400));
    }

    #[test]
    fn parse_limit_input_with_colon_is_hours_minutes() {
        assert_eq!(parse_limit_input("1:30"), Some(5400));
        assert_eq!(parse_limit_input("0:45"), Some(2700));
        assert_eq!(parse_limit_input("2:00"), Some(7200));
    }

    #[test]
    fn parse_limit_input_rejects_invalid() {
        assert_eq!(parse_limit_input(""), None);
        assert_eq!(parse_limit_input("   "), None);
        assert_eq!(parse_limit_input("abc"), None);
        assert_eq!(parse_limit_input("1:60"), None); // minutes > 59
        assert_eq!(parse_limit_input("1:ab"), None);
        assert_eq!(parse_limit_input("1:"), None);
    }

    #[test]
    fn parse_limit_input_trims_whitespace() {
        assert_eq!(parse_limit_input("  5  "), Some(300));
        assert_eq!(parse_limit_input(" 1:30 "), Some(5400));
    }
}
