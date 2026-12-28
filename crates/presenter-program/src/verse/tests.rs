use chrono::{Days, NaiveDate, Utc};
use presenter_core::bible::wall_tap::TapRefusal;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation, LiveEvent};

use super::*;
use crate::screens::told;

const PAGE: &str = "page-a1b2c3d4";

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 8).unwrap()
}

/// Ps 23:`verse` as a console shows it.
fn verse(verse: u16) -> Verse {
    let mut reference = BibleReference::new("Žalm", 23, verse, verse).unwrap();
    reference.book_code = Some("PSA".to_string());
    let translation = BibleTranslation::new("slk-seb", "", "");
    let text = format!("Verš {verse}");
    let passage = BiblePassage::new(reference, translation, text.clone());
    let label = format!("Žalm 23:{verse} (SEB)");
    let now = Utc::now();
    Verse {
        slide: BibleSlideOutput::new(text, label, "", "", now),
        broadcast: BibleBroadcast::new(passage, now),
        cut: false,
    }
}

/// A tap of a page that knows everything the wall shows now.
fn tap(memory: &Memory, seq: u64) -> WallTap {
    let wall = memory.wall.state();
    WallTap {
        page_id: PAGE.to_string(),
        seq,
        server_id: wall.server_id,
        tapped_after: i64::try_from(wall.now).unwrap(),
    }
}

fn text(memory: &Memory) -> Option<&str> {
    let verse = memory.wall.verse.as_ref()?;
    Some(&verse.slide.main_text)
}

/// The messages after `change`, by their name.
fn told_by(memory: &mut Memory, change: impl FnOnce(&mut Memory)) -> Vec<String> {
    let last = memory.shown(Utc::now());
    change(memory);
    let told = told(Some(&last), &memory.shown(Utc::now()));
    let told = told.iter().map(|event| match event {
        LiveEvent::Bible { broadcast } => format!("passage {}", broadcast.passage.text),
        LiveEvent::BibleSlide { output } => format!("slide {}", output.main_text),
        LiveEvent::BibleCleared => "no verse".to_string(),
        LiveEvent::BibleWall { wall } => format!("wall, a tap: {}", wall.source.is_some()),
        LiveEvent::BroadcastLive { enabled } => format!("live {enabled}"),
        other => panic!("not about the verse: {other:?}"),
    });
    told.collect()
}

#[test]
fn a_verse_is_told_also_when_the_same_one_is_shown_again() {
    let mut memory = Memory::new(Utc::now());
    for _ in 0..2 {
        let told = told_by(&mut memory, |memory| {
            memory.show_verse(Some(verse(1)), today());
        });
        assert_eq!(
            told,
            ["passage Verš 1", "slide Verš 1", "wall, a tap: false"]
        );
    }
    for _ in 0..2 {
        let told = told_by(&mut memory, |memory| memory.show_verse(None, today()));
        assert_eq!(told, ["no verse", "wall, a tap: false"]);
    }
    assert!(told_by(&mut memory, |_| ()).is_empty());
}

/// The rules themselves are tested with `WallOrder`; this is that a refused tap
/// changes nothing anywhere.
#[test]
fn a_tap_that_comes_too_late_changes_nothing() {
    let mut memory = Memory::new(Utc::now());
    let older = tap(&memory, 1);
    let newer = tap(&memory, 2);
    let told = told_by(&mut memory, |memory| {
        let shown = memory.tap_verse(Some(verse(2)), &newer, today());
        assert!(matches!(shown, Tapped::Now(answer) if answer.applied));
    });
    assert_eq!(
        told,
        ["passage Verš 2", "slide Verš 2", "wall, a tap: true"]
    );

    let told = told_by(&mut memory, |memory| {
        let late = memory.tap_verse(Some(verse(1)), &older, today());
        let Tapped::Not(answer) = late else {
            panic!("applied: {late:?}")
        };
        assert_eq!(answer.refusal, Some(TapRefusal::Superseded));
        // The second try of the one that is on: the page may stop waiting.
        let again = memory.tap_verse(Some(verse(2)), &newer, today());
        assert!(matches!(again, Tapped::Not(answer) if answer.applied));
    });
    assert_eq!((text(&memory), told), (Some("Verš 2"), Vec::new()));
    let verses = memory.wall.verses_of(today());
    assert_eq!(verses.len(), 1, "a refused verse was never on: {verses:?}");
}

#[test]
fn the_verses_of_today_leave_out_the_preachers_cuts() {
    let mut memory = Memory::new(Utc::now());
    let cut = Verse {
        cut: true,
        ..verse(3)
    };
    for verse in [Some(verse(1)), Some(cut), None] {
        memory.show_verse(verse, today());
    }
    let labels = |day| {
        let verses = memory.wall.verses_of(day).into_iter();
        verses.map(|verse| verse.label).collect::<Vec<_>>()
    };
    assert_eq!(labels(today()), ["Žalm 23:1"]);
    assert!(labels(today() + Days::new(1)).is_empty());
}

#[test]
fn a_passage_has_its_code_also_when_only_the_book_was_named() {
    let mut named = verse(1);
    named.broadcast.passage.reference.book_code = None;
    let passage = named.passage().unwrap();
    assert_eq!(
        (passage.book_code.as_str(), passage.book_number),
        ("PSA", 19)
    );
    assert_eq!(passage.translation_code, "slk-seb");
    assert_eq!((passage.verse_start, passage.verse_end), (1, 1));
    named.broadcast.passage.reference.book = "Neznáma kniha".to_string();
    assert_eq!(named.passage(), None);
}

#[test]
fn the_live_switch_is_told_when_it_changes() {
    let mut memory = Memory::new(Utc::now());
    let told = told_by(&mut memory, |memory| memory.set_live(true));
    assert_eq!(told, ["live true"]);
    assert!(told_by(&mut memory, |memory| memory.set_live(true)).is_empty());
}
