use std::time::Duration;

use presenter_api::stage::SlideOnStage;
use presenter_core::{
    AnimationPreset, Frame, NameplateSource, SceneKind, StreamElementProps, TextAlign, TextStyle,
};
use presenter_kit::{Refusal, Why};

use super::Plate;
use crate::fixture::Site;

fn text_style() -> TextStyle {
    TextStyle {
        font_family: "Inter".to_string(),
        size_pct: 6.0,
        color: "#ffffff".to_string(),
        weight: 700,
        align: TextAlign::Left,
        line_height: 1.1,
        shadow: None,
        outline: None,
        letter_spacing_em: None,
        uppercase: None,
        italic: None,
    }
}

fn lower_third(auto_hide_s: u32) -> StreamElementProps {
    StreamElementProps::LowerThird {
        frame: Frame {
            x_pct: 5.0,
            y_pct: 70.0,
            w_pct: 40.0,
            h_pct: 15.0,
        },
        bar_color: "#101828".to_string(),
        bar_opacity: 0.9,
        accent_color: "#38bdf8".to_string(),
        accent_width_pct: 1.5,
        primary_style: text_style(),
        secondary_style: text_style(),
        padding_pct: 2.0,
        animation: AnimationPreset::SlideLeft,
        in_ms: 400,
        out_ms: 300,
        auto_hide_s,
    }
}

#[tokio::test]
async fn a_name_goes_on_and_off_and_the_pages_are_told() {
    let site = Site::new().await;
    let anna = site.name("wide", "Anna").await;
    let boris = site.name("wide", "Boris").await;
    site.told();
    let plates = &site.graphics.nameplates;

    let shown = plates.show("wide", Plate::Person(anna)).await.unwrap();
    assert_eq!(shown.source, NameplateSource::Person);
    assert_eq!(shown.nameplate_id, Some(anna));
    assert_eq!(plates.on_air("wide"), Some(shown.clone()));
    let next = plates.toggle("wide", Plate::Person(boris)).await.unwrap();
    assert!(next.is_some_and(|next| next.seq > shown.seq));
    let off = plates.toggle("wide", Plate::Person(boris)).await.unwrap();
    assert_eq!(off, None);
    plates.show("wide", Plate::Person(anna)).await.unwrap();
    plates.hide("wide").await.unwrap();
    assert_eq!(plates.on_air("wide"), None);
    let told = ["Anna", "Boris", "none", "Anna", "none"];
    assert_eq!(site.told(), told.map(|name| format!("wide: name {name}")));

    assert!(plates.show("wide", Plate::Person(-1)).await.is_err());
    assert!(site.told().is_empty());
}

#[tokio::test]
async fn the_editor_draws_the_last_name_else_the_first_of_the_list() {
    let site = Site::new().await;
    let plates = &site.graphics.nameplates;
    site.output("wide").await;
    assert_eq!(plates.sample("wide").await.unwrap(), None);

    let anna = site.name("wide", "Anna").await;
    let boris = site.name("wide", "Boris").await;
    site.told();
    let sample = async || plates.sample("wide").await.unwrap().unwrap().nameplate_id;
    assert_eq!(sample().await, Some(anna));
    plates.show("wide", Plate::Person(boris)).await.unwrap();
    plates.hide("wide").await.unwrap();
    assert_eq!(sample().await, Some(boris));
    assert_eq!(plates.on_air("wide"), None, "nothing went on air");
    assert_eq!(site.told().len(), 2, "a sample is told to nobody");
}

#[tokio::test]
async fn without_a_song_on_the_stage_its_name_is_refused() {
    let site = Site::new().await;
    site.output("wide").await;
    let shown = site.graphics.nameplates.show("wide", Plate::Song).await;
    let refused: Refusal = shown.unwrap_err().downcast().unwrap();
    assert_eq!(refused.why, Why::Off);
}

/// #956: whatever form the number of the setlist takes; a number that belongs to
/// the title stays.
#[tokio::test]
async fn the_name_of_a_song_is_its_title_without_the_number() {
    let site = Site::new().await;
    site.output("wide").await;
    let songbook = &site.songbook;
    let library = songbook.libraries.add("Songs").await.unwrap();
    for (title, name) in [
        ("040 Žalm 8", "Žalm 8"),
        ("100. Nad všetko", "Nad všetko"),
        ("137, Tancuj", "Tancuj"),
        ("102 10 000 hlasov", "10 000 hlasov"),
        ("Dom na skale", "Dom na skale"),
    ] {
        let song = songbook.songs.add(library.id, title, None).await.unwrap();
        let song = song.presentation;
        let slide = SlideOnStage {
            presentation_id: song.id,
            current_slide_id: song.slides[0].id,
            playlist_id: None,
            entry_index: None,
        };
        site.program.choose(slide).await.unwrap();
        let shown = site.graphics.nameplates.show("wide", Plate::Song).await;
        let shown = shown.unwrap();
        assert_eq!(shown.primary, name, "{title:?}");
        assert_eq!(shown.secondary, "Songs");
    }
}

#[tokio::test]
async fn a_name_hides_itself_after_the_time_of_its_element() {
    let site = Site::new().await;
    let anna = site.name("wide", "Anna").await;
    let plates = &site.graphics.nameplates;
    plates.show("wide", Plate::Person(anna)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(plates.on_air("wide").is_some(), "no element has a time");

    let scene = site.scene("wide", "Base", SceneKind::Base).await;
    site.element(scene, lower_third(1)).await;
    plates.show("wide", Plate::Person(anna)).await.unwrap();
    site.told();
    for _ in 0..50 {
        if plates.on_air("wide").is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(plates.on_air("wide"), None);
    assert_eq!(site.told(), ["wide: name none"]);
}

/// The moment the time of one name is over, another one is put on.
#[tokio::test]
async fn a_name_that_hides_itself_never_takes_the_next_one_off() {
    for hides_first in [true, false] {
        let site = Site::new().await;
        let anna = site.name("wide", "Anna").await;
        let boris = site.name("wide", "Boris").await;
        let plates = &site.graphics.nameplates;
        let first = plates.show("wide", Plate::Person(anna)).await.unwrap();

        let turn = site.graphics.changes.hold().await;
        let hide = {
            let (plates, seq) = (plates.clone(), first.seq);
            async move { plates.hide_if_still("wide".to_string(), seq).await }
        };
        let show = {
            let plates = plates.clone();
            async move { plates.show("wide", Plate::Person(boris)).await.map(|_| ()) }
        };
        // They wait for the turn in the order they came.
        let both = if hides_first {
            let hide = tokio::spawn(hide);
            settle().await;
            [hide, tokio::spawn(show)]
        } else {
            let show = tokio::spawn(show);
            settle().await;
            [show, tokio::spawn(hide)]
        };
        settle().await;
        drop(turn);
        for one in both {
            one.await.unwrap().unwrap();
        }

        let shown = plates.on_air("wide").map(|shown| shown.primary);
        assert_eq!(
            shown.as_deref(),
            Some("Boris"),
            "hides first: {hides_first}"
        );
        let told = site.told();
        assert_eq!(told.last().unwrap(), "wide: name Boris");
        let hidden = told.contains(&"wide: name none".to_string());
        assert_eq!(hidden, hides_first);
    }
}

/// Everything that can go on has gone on.
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}
