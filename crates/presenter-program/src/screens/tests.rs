use std::sync::Arc;

use chrono::Utc;
use presenter_api::stage::Texts;
use presenter_core::{StageDisplayLayout, StageTextMode, TimerCommand};
use uuid::Uuid;

use super::*;
use crate::fixture::{on_stage, song};
use crate::memory::Memory;
use crate::shown::TextsOnStage;

/// The messages after `change`, the pictures by their layout.
fn told_by(memory: &mut Memory, change: impl FnOnce(&mut Memory)) -> Vec<String> {
    let last = memory.shown(Utc::now());
    change(memory);
    let told = told(Some(&last), &memory.shown(Utc::now()));
    let told = told.iter().map(|event| match event {
        LiveEvent::Stage { snapshot } => snapshot.layout.code.clone(),
        LiveEvent::StageLayout { code } => format!("layout {code}"),
        LiveEvent::StageTextMode { mode } => format!("text mode {mode}"),
        LiveEvent::Timers { .. } => "timers".to_string(),
        other => panic!("not about the stage: {other:?}"),
    });
    told.collect()
}

fn choose_layout(code: &'static str) -> impl FnOnce(&mut Memory) {
    move |memory| memory.choose_layout(StageDisplayLayout::chosen(code).unwrap())
}

fn texts(current_text: &str) -> impl FnOnce(&mut Memory) {
    let texts = Texts {
        current_text: current_text.to_string(),
        ..Texts::default()
    };
    move |memory| memory.texts = Arc::new(TextsOnStage::of(texts, |_| None))
}

#[test]
fn a_slide_goes_to_the_crew_and_the_displays_also_when_chosen_again() {
    let grace = song("Grace", &["one", "two"]);
    let mut memory = Memory::new(Utc::now());
    for _ in 0..2 {
        let told = told_by(&mut memory, |memory| {
            memory.choose(on_stage(&grace, 0), None, Uuid::new_v4());
        });
        assert_eq!(told, ["camera-crew", "worship-snv"]);
    }
    assert!(told_by(&mut memory, |_| ()).is_empty());
}

#[test]
fn a_layout_is_told_once_and_drawn_only_for_the_displays() {
    let mut memory = Memory::new(Utc::now());
    let told = told_by(&mut memory, choose_layout("timer"));
    assert_eq!(told, ["layout timer", "timer"]);
    assert!(told_by(&mut memory, choose_layout("timer")).is_empty());
}

/// The layouts `api` show the texts of the other program, never the song.
#[test]
fn a_song_does_not_go_to_a_layout_of_another_program() {
    let grace = song("Grace", &["one"]);
    let mut memory = Memory::new(Utc::now());
    choose_layout("api")(&mut memory);
    let told = told_by(&mut memory, |memory| {
        memory.choose(on_stage(&grace, 0), None, Uuid::new_v4());
    });
    assert_eq!(told, ["camera-crew"]);
    assert_eq!(told_by(&mut memory, texts("Haleluja")), ["api"]);
    // A display that missed them has them when they are sent again.
    assert_eq!(told_by(&mut memory, texts("Haleluja")), ["api"]);
    let told = told_by(&mut memory, |memory| {
        memory.set_text_mode(StageTextMode::Original);
    });
    assert_eq!(told, ["text mode original", "api"]);
    let told = told_by(&mut memory, |memory| {
        memory.set_text_mode(StageTextMode::Original);
    });
    assert!(told.is_empty());

    choose_layout("worship-pp")(&mut memory);
    assert!(told_by(&mut memory, texts("Sláva")).is_empty());
    let told = told_by(&mut memory, |memory| {
        memory.set_text_mode(StageTextMode::Both);
    });
    assert_eq!(told, ["text mode both"]);
    // They were kept, and are there with the layout.
    let told = told_by(&mut memory, choose_layout("api"));
    assert_eq!(told, ["layout api", "api"]);
    let picture = memory.shown(Utc::now()).on_the_displays();
    assert_eq!(picture.current.unwrap().main, "Sláva");
}

#[test]
fn the_timers_tell_only_themselves() {
    let mut memory = Memory::new(Utc::now());
    let told = told_by(&mut memory, |memory| memory.tick(Utc::now()));
    assert_eq!(told, ["timers"]);
    let told = told_by(&mut memory, |memory| {
        let command = TimerCommand::StartPreach;
        memory.command_timers(&command, Utc::now()).unwrap();
    });
    assert_eq!(told, ["timers"]);
}
