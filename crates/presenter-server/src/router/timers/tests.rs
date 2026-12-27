//! What the clock drives, which the recorded answers leave out.

use chrono::{Local, Timelike};
use presenter_api::timers::{CommandTimers, ReadTimers};
use presenter_core::{CountdownTimerSnapshot, TimerCommand, TimerState};

use crate::router::asked::asked;
use crate::state::AppState;

#[tokio::test]
async fn before_a_command_the_countdown_goes_to_a_start_ahead_with_its_local_time() {
    let state = AppState::in_memory().await.unwrap();
    let timers = asked(&state, ReadTimers, (), ()).await.unwrap();
    let start = timers.countdown_to_start;
    assert!(start.seconds_remaining > 0);
    // HH:MM:SS
    assert!(start.target_local.len() >= 7, "{}", start.target_local);
    assert_eq!(timers.preach_timer.state, TimerState::Idle);
}

async fn after(state: &AppState, command: TimerCommand) -> CountdownTimerSnapshot {
    let timers = asked(state, CommandTimers, (), command).await;
    timers.unwrap().countdown_to_start
}

#[tokio::test]
async fn a_start_is_set_by_the_time_on_the_clock_of_the_church() {
    let state = AppState::in_memory().await.unwrap();
    let in_two_hours = TimerCommand::SetCountdownTargetLocal {
        hours: (Local::now().hour() + 2) % 24,
        minutes: 0,
    };
    let start = after(&state, in_two_hours).await;
    assert!(start.seconds_remaining > 0);
    assert!(!start.target_local.is_empty());
}

#[tokio::test]
async fn five_minutes_more_are_three_hundred_seconds_more() {
    let state = AppState::in_memory().await.unwrap();
    let before = asked(&state, ReadTimers, (), ()).await.unwrap();
    let later = TimerCommand::AdjustCountdownTarget { offset_minutes: 5 };
    let start = after(&state, later).await;
    let more = start.seconds_remaining - before.countdown_to_start.seconds_remaining;
    assert!((295..=305).contains(&more), "{more}");
}
