//! What holds for every change: it is stored whole or not at all, the pages are
//! told of one after another, also when the page that asked has left, and what
//! they were told last is what the database has.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use presenter_api::stream::nameplates::PlateText;
use presenter_api::stream::outputs::OutputEdit;
use presenter_api::stream::presets::NewPreset;
use presenter_api::stream::scenes::{SceneEdit, SceneOrder};
use presenter_core::{SceneKind, STREAM_TRANSITION_MAX_MS};
use presenter_kit::{left_after, sha256_hex};

use crate::fixture::{in_words, Site};
use crate::test_fonts::GRUPPO_TTF;
use crate::{Graphics, Plate, StandIn};

fn named(name: &str) -> OutputEdit {
    OutputEdit {
        name: Some(name.to_string()),
        ..OutputEdit::default()
    }
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nand the rest";

/// Both halls have their files there: with another name of a folder every row stays
/// without its file.
async fn has_its_files_in(site: &Site, folder: &Path) {
    let graphics = &site.graphics;
    graphics.assets.add(None, PNG).await.unwrap();
    graphics.fonts.add(None, GRUPPO_TTF).await.unwrap();
    let photo = StandIn {
        id: "photo",
        name: "01.png",
        mime: "image/png",
        bytes: PNG,
        copy: None,
    };
    graphics.playback.has("photographs", &[photo]).await;

    for file in [
        format!("{}.png", sha256_hex(PNG)),
        format!("fonts/{}.ttf", sha256_hex(GRUPPO_TTF)),
        "playback/photographs/photo.png".to_string(),
    ] {
        assert!(folder.join(&file).is_file(), "{file}");
    }
}

#[tokio::test]
async fn the_files_lie_beside_the_database_or_where_the_site_says() {
    let site = Site::new().await;
    has_its_files_in(&site, &site.folder.path().join("stream-assets")).await;

    let elsewhere = tempfile::tempdir().unwrap();
    let folder = elsewhere.path().to_str().unwrap();
    let site = Site::with(&[("PRESENTER_STREAM_ASSETS_DIR", folder)]).await;
    has_its_files_in(&site, elsewhere.path()).await;
}

#[tokio::test]
async fn a_refused_field_leaves_everything_as_it_was() {
    let site = Site::new().await;
    let scene = site.scene("wide", "Base", SceneKind::Base).await;
    let outputs = &site.graphics.outputs;
    let before = outputs.read("wide", None).await.unwrap();
    site.told();

    let too_long = STREAM_TRANSITION_MAX_MS + 1;
    let output = OutputEdit {
        default_transition_ms: Some(too_long),
        ..named("Other")
    };
    assert!(outputs.edit("wide", output).await.is_err());
    let edit = SceneEdit {
        name: Some("Other".to_string()),
        transition_ms: Some(Some(too_long)),
    };
    assert!(site.graphics.scenes.edit(scene, edit).await.is_err());

    assert_eq!(outputs.read("wide", None).await.unwrap(), before);
    assert!(site.told().is_empty());
}

#[tokio::test]
async fn a_change_is_told_also_when_its_page_has_left() {
    let site = Site::new().await;
    let scene = site.scene("wide", "Base", SceneKind::Base).await;
    let name = site.name("wide", "Anna").await;
    site.told();
    let graphics = &site.graphics;

    assert!(left_after(0, graphics.outputs.edit("wide", named("Other")))
        .await
        .is_none());
    let show = graphics.on_air.show("wide", Some(scene));
    assert!(left_after(0, show).await.is_none());
    let show = graphics.nameplates.show("wide", Plate::Person(name));
    assert!(left_after(0, show).await.is_none());

    let revision = site.revision("wide").await;
    drop(graphics.changes.hold().await);
    let expected = [
        format!("wide: scenes {}", revision + 1),
        format!("wide: shows {scene} []"),
        "wide: name Anna".to_string(),
    ];
    let mut told = Vec::new();
    for _ in 0..100 {
        told.extend(site.told());
        if told.len() == expected.len() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(told, expected);
}

/// The first ones are told the slowest: without a turn the last one told would be
/// one of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn of_many_changes_at_once_the_last_one_told_is_what_is_stored() {
    let site = Site::new().await;
    let mut scenes = Vec::new();
    for name in ["A", "B", "C", "D"] {
        scenes.push(site.scene("wide", name, SceneKind::Base).await);
    }
    let graphics = Arc::new(site.graphics.clone());
    site.told();
    site.hears_slowly(8);
    let at_once = scenes.into_iter().map(|scene| {
        let graphics = Arc::clone(&graphics);
        tokio::spawn(async move {
            let edit = SceneEdit {
                name: Some(format!("Scene {scene}")),
                transition_ms: None,
            };
            graphics.scenes.edit(scene, edit).await.unwrap();
            graphics.on_air.show("wide", Some(scene)).await.unwrap();
        })
    });
    for change in at_once.collect::<Vec<_>>() {
        change.await.unwrap();
    }

    let told = site.told();
    let last = |what: &str| told.iter().rfind(|told| told.contains(what)).cloned();
    let now = graphics.now().await;
    let now: Vec<String> = now.iter().map(in_words).collect();
    assert!(now.contains(&last("shows").unwrap()), "{told:?}\n{now:?}");
    let revision = site.revision("wide").await;
    assert_eq!(last("scenes"), Some(format!("wide: scenes {revision}")));
}

/// The mirror of Drive looks at the elements again when there may be other ones.
#[tokio::test]
async fn only_another_scene_or_element_wakes_the_mirror() {
    let site = Site::new().await;
    let changes = site.graphics.changes.follow();
    let scene = site.scene("wide", "Base", SceneKind::Base).await;
    let name = site.name("wide", "Anna").await;
    let before = *changes.borrow();
    assert!(before > 0);

    let graphics = &site.graphics;
    graphics.on_air.show("wide", Some(scene)).await.unwrap();
    let plate = Plate::Person(name);
    graphics.nameplates.show("wide", plate).await.unwrap();
    assert_eq!(*changes.borrow(), before);

    graphics.scenes.delete(scene).await.unwrap();
    assert_eq!(*changes.borrow(), before + 1);
}

#[tokio::test]
async fn an_output_and_its_scenes_are_told_with_their_revision() {
    let site = Site::new().await;
    let graphics = &site.graphics;
    let a = site.scene("wide", "A", SceneKind::Base).await;
    let b = site.scene("wide", "B", SceneKind::Overlay).await;
    let revision = site.revision("wide").await;
    let told = site.told();
    assert_eq!(told.last(), Some(&format!("wide: scenes {revision}")));

    let order = SceneOrder {
        ids: vec![b, a],
        preset_id: None,
    };
    graphics.scenes.order("wide", order).await.unwrap();
    graphics.scenes.delete(a).await.unwrap();
    assert_eq!(
        site.told(),
        [
            format!("wide: scenes {}", revision + 1),
            format!("wide: scenes {}", revision + 2),
        ]
    );
    let output = graphics.outputs.read("wide", None).await.unwrap();
    assert_eq!(output.scenes.len(), 1);
    assert_eq!(output.scenes[0].id, b);
}

#[tokio::test]
async fn one_base_scene_is_on_air_and_the_overlays_by_themselves() {
    let site = Site::new().await;
    let on_air = &site.graphics.on_air;
    let a = site.scene("wide", "A", SceneKind::Base).await;
    let b = site.scene("wide", "B", SceneKind::Base).await;
    let over = site.scene("wide", "Over", SceneKind::Overlay).await;
    let revision = site.revision("wide").await;
    site.told();

    on_air.show("wide", Some(a)).await.unwrap();
    on_air.show("wide", Some(b)).await.unwrap();
    let shown = on_air.toggle_overlay("wide", over).await.unwrap();
    assert_eq!(shown, on_air.now("wide").await.unwrap());
    on_air.overlay("wide", over, false).await.unwrap();
    on_air.toggle_overlay("wide", over).await.unwrap();
    on_air.clear("wide").await.unwrap();
    assert_eq!(
        site.told(),
        [
            format!("wide: shows {a} []"),
            format!("wide: shows {b} []"),
            format!("wide: shows {b} [{over}]"),
            format!("wide: shows {b} []"),
            format!("wide: shows {b} [{over}]"),
            "wide: shows none []".to_string(),
        ]
    );
    assert_eq!(site.revision("wide").await, revision, "no other scenes");
}

#[tokio::test]
async fn a_scene_of_another_kind_or_output_is_not_put_on() {
    let site = Site::new().await;
    let over = site.scene("wide", "Over", SceneKind::Overlay).await;
    let foreign = site.scene("other", "Base", SceneKind::Base).await;
    site.told();
    let on_air = &site.graphics.on_air;
    assert!(on_air.show("wide", Some(over)).await.is_err());
    assert!(on_air.show("wide", Some(foreign)).await.is_err());
    assert!(on_air.now("nowhere").await.is_err());
    assert!(site.told().is_empty());
}

/// A restart is another `Graphics` on the same database. A name does not come back
/// in front of the people by itself.
#[tokio::test]
async fn after_a_restart_a_page_is_told_the_scenes_and_no_name() {
    let site = Site::new().await;
    let base = site.scene("wide", "Base", SceneKind::Base).await;
    let name = site.name("wide", "Anna").await;
    let graphics = &site.graphics;
    graphics.on_air.show("wide", Some(base)).await.unwrap();
    let plate = Plate::Person(name);
    graphics.nameplates.show("wide", plate).await.unwrap();

    let of_wide = async |graphics: &Graphics| {
        let now = graphics.now().await;
        let now = now.iter().map(in_words);
        now.filter(|told| told.starts_with("wide"))
            .collect::<Vec<_>>()
    };
    let shows = format!("wide: shows {base} []");
    assert_eq!(of_wide(graphics).await, [&shows, "wide: name Anna"]);
    let restarted = site.restarted();
    assert_eq!(of_wide(&restarted).await, [&shows, "wide: name none"]);
}

#[tokio::test]
async fn a_deleted_output_takes_its_name_off() {
    let site = Site::new().await;
    let name = site.name("wide", "Anna").await;
    let graphics = &site.graphics;
    let plate = Plate::Person(name);
    graphics.nameplates.show("wide", plate).await.unwrap();
    site.told();
    graphics.outputs.delete("wide").await.unwrap();
    assert_eq!(site.told(), ["wide: name none"]);

    site.output("wide").await;
    assert_eq!(graphics.nameplates.on_air("wide"), None);
    let sample = graphics.nameplates.sample("wide").await.unwrap();
    assert_eq!(sample, None, "also the editor does not draw it");
}

#[tokio::test]
async fn a_switched_preset_is_told_for_every_output_once() {
    let site = Site::new().await;
    let graphics = &site.graphics;
    let base = site.scene("wide", "Base", SceneKind::Base).await;
    graphics.on_air.show("wide", Some(base)).await.unwrap();
    let first = graphics.presets.list().await.unwrap()[0].id;
    site.told();

    let new = NewPreset {
        name: "Other".to_string(),
        from_preset_id: Some(first),
    };
    let other = graphics.presets.add(new).await.unwrap().id;
    let renamed = graphics.presets.rename(other, "Another").await.unwrap();
    assert_eq!(renamed.name, "Another");
    let list = format!("presets, {first} is on air");
    assert_eq!(site.told(), [&*list, &*list], "nothing for the outputs");

    graphics.presets.switch(other).await.unwrap();
    let told = site.told();
    let revision = site.revision("wide").await;
    let of_wide = told.iter().filter(|told| told.starts_with("wide"));
    assert_eq!(
        of_wide.collect::<Vec<_>>(),
        [
            &format!("wide: scenes {revision}"),
            &format!("wide: shows {base} []"),
        ]
    );
    let last = told.last().unwrap();
    assert_eq!(*last, format!("presets, {other} is on air"));

    graphics.presets.switch(other).await.unwrap();
    assert!(site.told().is_empty(), "it is on air already");
}

#[tokio::test]
async fn a_scene_of_its_own_is_told_with_what_is_on_air() {
    let site = Site::new().await;
    let graphics = &site.graphics;
    let base = site.scene("wide", "Base", SceneKind::Base).await;
    graphics.on_air.show("wide", Some(base)).await.unwrap();
    let first = graphics.presets.list().await.unwrap()[0].id;
    let new = NewPreset {
        name: "Other".to_string(),
        from_preset_id: Some(first),
    };
    let other = graphics.presets.add(new).await.unwrap().id;
    graphics.presets.switch(other).await.unwrap();
    site.told();

    let told = async |shown: i64| {
        let revision = site.revision("wide").await;
        let scenes = format!("wide: scenes {revision}");
        assert_eq!(site.told(), [scenes, format!("wide: shows {shown} []")]);
    };
    let own = graphics.presets.fork(other, base).await.unwrap().id;
    assert_ne!(own, base);
    told(own).await;
    graphics.presets.reshare(other, own).await.unwrap();
    told(base).await;
}

#[tokio::test]
async fn a_changed_list_of_names_is_told_by_its_output() {
    let site = Site::new().await;
    let anna = site.name("wide", "Anna").await;
    let boris = site.name("wide", "Boris").await;
    site.told();
    let plates = &site.graphics.nameplates;
    let text = PlateText {
        primary_text: "Anna Nová".to_string(),
        secondary_text: "hosť".to_string(),
    };
    plates.edit(anna, text).await.unwrap();
    plates.order("wide", vec![boris, anna]).await.unwrap();
    plates.delete(boris).await.unwrap();
    assert_eq!(site.told(), ["wide: list of names"; 3]);
    let list = plates.list("wide").await.unwrap();
    let names: Vec<_> = list.iter().map(|plate| &plate.primary_text).collect();
    assert_eq!(names, ["Anna Nová"]);
}
