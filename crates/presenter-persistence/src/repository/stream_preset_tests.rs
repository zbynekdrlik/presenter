//! #1022 composition presets: linked scenes, fork / reshare / unlink, switch
//! and the migration's default preset. One isolated DB per test (`repo()`).

use super::stream_tests::{frame, repo};
use super::RepositoryError;
use presenter_core::stream::{ImageFit, SceneKind, StreamElementProps};
use presenter_core::{ContentTransition, PlaybackFiles, PlaybackMusic};
use sea_orm::ConnectionTrait;

fn color(hex: &str) -> StreamElementProps {
    StreamElementProps::Color {
        color: hex.to_string(),
        frame: frame(),
        opacity: 1.0,
    }
}

fn names(def: &presenter_core::StreamOutputDef) -> Vec<String> {
    def.scenes.iter().map(|s| s.name.clone()).collect()
}

async fn conflict_of(result: anyhow::Result<impl Sized>) -> bool {
    matches!(
        result
            .err()
            .and_then(|e| e.downcast::<RepositoryError>().ok()),
        Some(RepositoryError::Conflict(_) | RepositoryError::ConflictDetail(_))
    )
}

#[tokio::test]
async fn migration_seeds_one_active_default_preset() {
    let repo = repo().await;
    let presets = repo.list_stream_presets().await.unwrap();
    assert_eq!(presets.len(), 1);
    assert_eq!(presets[0].name, "Predvolený");
    assert!(presets[0].is_active);
    // A scene created without a preset lands in the active one.
    repo.create_stream_output("p-seed", "Seed").await.unwrap();
    repo.create_stream_scene_in("p-seed", "Úvod", SceneKind::Base, None)
        .await
        .unwrap();
    let def = repo.load_output_def("p-seed").await.unwrap();
    assert_eq!(def.preset_id, Some(presets[0].id));
    assert_eq!(names(&def), vec!["Úvod"]);
    assert!(def.scenes[0].shared_from.is_none());
}

#[tokio::test]
async fn new_preset_links_every_scene_and_activates_nothing() {
    let repo = repo().await;
    let snv = repo.active_stream_preset().await.unwrap();
    repo.create_stream_output("p-link", "Link").await.unwrap();
    let (base, _) = repo
        .create_stream_scene_in("p-link", "pre", SceneKind::Base, None)
        .await
        .unwrap();
    let (overlay, _) = repo
        .create_stream_scene_in("p-link", "logo", SceneKind::Overlay, None)
        .await
        .unwrap();
    repo.set_active_scene("p-link", Some(base.id))
        .await
        .unwrap();
    repo.set_overlay_active("p-link", overlay.id, true)
        .await
        .unwrap();
    let before = repo.get_stream_show_state("p-link").await.unwrap();

    let pp = repo.create_stream_preset("PP", Some(snv.id)).await.unwrap();
    assert!(!pp.is_active);
    assert_eq!(repo.active_stream_preset().await.unwrap().id, snv.id);
    assert_eq!(repo.get_stream_show_state("p-link").await.unwrap(), before);

    let linked = repo
        .load_output_def_for("p-link", Some(pp.id))
        .await
        .unwrap();
    assert_eq!(
        linked.scenes.iter().map(|s| s.id).collect::<Vec<_>>(),
        vec![base.id, overlay.id]
    );
    assert!(linked
        .scenes
        .iter()
        .all(|s| s.shared_from.as_ref().map(|o| o.name.as_str()) == Some("Predvolený")));
    // It remembers the source's current look.
    assert_eq!(linked.active_scene_id, Some(base.id));
    assert!(linked.scenes[1].is_active);

    // Improving the scene in its owner improves it in the linked preset.
    repo.create_stream_element(base.id, color("#ff0000"))
        .await
        .unwrap();
    let linked = repo
        .load_output_def_for("p-link", Some(pp.id))
        .await
        .unwrap();
    assert_eq!(linked.scenes[0].elements.len(), 1);
}

#[tokio::test]
async fn fork_makes_an_independent_copy_and_reshare_links_back() {
    let repo = repo().await;
    let snv = repo.active_stream_preset().await.unwrap();
    repo.create_stream_output("p-fork", "Fork").await.unwrap();
    let (base, _) = repo
        .create_stream_scene_in("p-fork", "účet", SceneKind::Base, None)
        .await
        .unwrap();
    repo.create_stream_element(base.id, color("#112233"))
        .await
        .unwrap();
    let xmas = repo
        .create_stream_preset("Vianočný koncert", Some(snv.id))
        .await
        .unwrap();

    let (copy, on) = repo.fork_stream_scene(xmas.id, base.id).await.unwrap();
    assert_eq!(on.slug, "p-fork");
    assert_ne!(copy.id, base.id);
    assert_eq!(copy.name, "účet");
    assert_eq!(copy.forked_from_scene_id, Some(base.id));
    assert!(copy.shared_from.is_none());
    assert_eq!(copy.elements.len(), 1);
    // Editing the copy leaves the owner's scene unchanged.
    repo.update_stream_element(copy.elements[0].id, color("#445566"))
        .await
        .unwrap();
    let owner = repo.load_output_def("p-fork").await.unwrap();
    assert_eq!(owner.scenes[0].elements[0].props, color("#112233"));
    let own = repo
        .load_output_def_for("p-fork", Some(xmas.id))
        .await
        .unwrap();
    assert_eq!(own.scenes[0].elements[0].props, color("#445566"));
    // Forking an own scene is refused.
    assert!(repo.fork_stream_scene(xmas.id, copy.id).await.is_err());

    let on = repo.reshare_stream_scene(xmas.id, copy.id).await.unwrap();
    assert_eq!(on.slug, "p-fork");
    let back = repo
        .load_output_def_for("p-fork", Some(xmas.id))
        .await
        .unwrap();
    assert_eq!(back.scenes[0].id, base.id);
    assert!(back.scenes[0].shared_from.is_some());
    assert!(repo.load_output_def("p-fork").await.unwrap().scenes.len() == 1);
}

#[tokio::test]
async fn switch_changes_every_output_and_remembers_each_presets_look() {
    let repo = repo().await;
    let snv = repo.active_stream_preset().await.unwrap();
    repo.create_stream_output("p-sw-a", "A").await.unwrap();
    repo.create_stream_output("p-sw-b", "B").await.unwrap();
    let (a_snv, _) = repo
        .create_stream_scene_in("p-sw-a", "a-snv", SceneKind::Base, None)
        .await
        .unwrap();
    let (b_snv, _) = repo
        .create_stream_scene_in("p-sw-b", "b-snv", SceneKind::Base, None)
        .await
        .unwrap();
    repo.set_active_scene("p-sw-a", Some(a_snv.id))
        .await
        .unwrap();
    repo.set_active_scene("p-sw-b", Some(b_snv.id))
        .await
        .unwrap();
    let pp = repo.create_stream_preset("PP", Some(snv.id)).await.unwrap();
    let (a_pp, _) = repo.fork_stream_scene(pp.id, a_snv.id).await.unwrap();
    repo.edit_stream_scene(a_pp.id, Some("a-pp"), None)
        .await
        .unwrap();
    let rev_before = repo
        .get_stream_show_state("p-sw-b")
        .await
        .unwrap()
        .config_revision;

    // Activation of a scene outside the active preset is refused.
    assert!(repo
        .set_active_scene("p-sw-a", Some(a_pp.id))
        .await
        .is_err());

    let (switched, on) = repo.switch_stream_preset(pp.id).await.unwrap();
    assert!(switched.id == pp.id && switched.is_active);
    let slugs: Vec<&str> = on.iter().map(|on| on.slug.as_str()).collect();
    assert!(slugs.contains(&"p-sw-a") && slugs.contains(&"p-sw-b"));
    assert!(slugs.is_sorted());
    for on in &on {
        let stored = repo.get_stream_show_state(&on.slug).await.unwrap();
        assert_eq!(on.shown, stored, "{}", on.slug);
    }
    let a = repo.load_output_def("p-sw-a").await.unwrap();
    assert_eq!(a.active_scene_id, Some(a_pp.id));
    assert_eq!(names(&a), vec!["a-pp"]);
    let b = repo.get_stream_show_state("p-sw-b").await.unwrap();
    assert_eq!(
        b.active_scene_id,
        Some(b_snv.id),
        "linked scene stays on air"
    );
    assert!(b.config_revision > rev_before);

    // Change PP's look, switch back: SNV's own look returns, PP's is kept.
    repo.set_active_scene("p-sw-b", None).await.unwrap();
    repo.switch_stream_preset(snv.id).await.unwrap();
    assert_eq!(
        repo.get_stream_show_state("p-sw-a")
            .await
            .unwrap()
            .active_scene_id,
        Some(a_snv.id)
    );
    assert_eq!(
        repo.get_stream_show_state("p-sw-b")
            .await
            .unwrap()
            .active_scene_id,
        Some(b_snv.id)
    );
    let pp_b = repo
        .load_output_def_for("p-sw-b", Some(pp.id))
        .await
        .unwrap();
    assert_eq!(pp_b.active_scene_id, None);
    // Switching to the active preset changes nothing.
    let (_, on) = repo.switch_stream_preset(snv.id).await.unwrap();
    assert!(on.is_empty());
}

#[tokio::test]
async fn delete_and_unlink_rules() {
    let repo = repo().await;
    let snv = repo.active_stream_preset().await.unwrap();
    repo.create_stream_output("p-del", "Del").await.unwrap();
    let (shared, _) = repo
        .create_stream_scene_in("p-del", "pre", SceneKind::Base, None)
        .await
        .unwrap();
    let pp = repo.create_stream_preset("PP", Some(snv.id)).await.unwrap();
    let (own, _) = repo
        .create_stream_scene_in("p-del", "pre-pp", SceneKind::Base, Some(pp.id))
        .await
        .unwrap();
    // A name is free per preset: SNV may get "pre-pp" too.
    repo.create_stream_scene_in("p-del", "pre-pp", SceneKind::Base, None)
        .await
        .unwrap();
    // …but not twice in one preset.
    assert!(
        conflict_of(
            repo.create_stream_scene_in("p-del", "PRE", SceneKind::Base, Some(pp.id))
                .await
        )
        .await
    );

    assert!(conflict_of(repo.delete_stream_preset(snv.id).await).await);
    let three = repo
        .create_stream_preset("Tretí", Some(pp.id))
        .await
        .unwrap();
    // PP's own scene is linked by "Tretí": PP cannot go yet.
    assert!(conflict_of(repo.delete_stream_preset(pp.id).await).await);
    let third = repo
        .load_output_def_for("p-del", Some(three.id))
        .await
        .unwrap();
    let owner_of = |name: &str| {
        third
            .scenes
            .iter()
            .find(|s| s.name == name)
            .and_then(|s| s.shared_from.clone())
            .map(|o| o.name)
    };
    // A chain links to the OWNING scene, never to a link.
    assert_eq!(owner_of("pre").as_deref(), Some("Predvolený"));
    assert_eq!(owner_of("pre-pp").as_deref(), Some("PP"));

    repo.delete_stream_preset(three.id).await.unwrap();
    repo.unlink_stream_scene(pp.id, shared.id).await.unwrap();
    assert!(repo.unlink_stream_scene(pp.id, own.id).await.is_err());
    let pp_def = repo
        .load_output_def_for("p-del", Some(pp.id))
        .await
        .unwrap();
    assert_eq!(names(&pp_def), vec!["pre-pp"]);
    // Unlinking never touched the owner.
    assert!(names(&repo.load_output_def("p-del").await.unwrap()).contains(&"pre".to_string()));
    repo.delete_stream_preset(pp.id).await.unwrap();
    assert_eq!(repo.list_stream_presets().await.unwrap().len(), 1);
}

#[tokio::test]
async fn preset_names_are_checked() {
    let repo = repo().await;
    assert!(repo.create_stream_preset("  ", None).await.is_err());
    assert!(conflict_of(repo.create_stream_preset("predvolený", None).await).await);
    let empty = repo.create_stream_preset("Prázdny", None).await.unwrap();
    let renamed = repo.rename_stream_preset(empty.id, "SNV").await.unwrap();
    assert_eq!(renamed.name, "SNV");
    assert!(conflict_of(repo.rename_stream_preset(empty.id, "Predvolený").await).await);
}

#[tokio::test]
async fn migration_moves_existing_scenes_into_the_default_preset_keeping_the_look() {
    use presenter_migration::{Migrator, MigratorTrait};
    use sea_orm::{ConnectOptions, ConnectionTrait, Database};
    let mut opts = ConnectOptions::new("sqlite::memory:");
    opts.max_connections(1).min_connections(1);
    let db = Database::connect(opts).await.unwrap();
    db.execute_unprepared("PRAGMA foreign_keys = ON")
        .await
        .unwrap();
    // Every migration BEFORE the presets one (a later migration may follow it).
    let before = Migrator::migrations()
        .iter()
        .position(|m| m.name() == "m20261202_000001_stream_presets")
        .unwrap() as u32;
    Migrator::up(&db, Some(before)).await.unwrap();
    let ts = "2026-12-01T00:00:00+00:00";
    db.execute_unprepared(&format!(
        "INSERT INTO stream_outputs (slug, name, created_at, updated_at) \
         VALUES ('pre', 'Pre', '{ts}', '{ts}'); \
         INSERT INTO stream_scenes (output_id, name, kind, position, is_active, created_at, updated_at) \
         VALUES ((SELECT id FROM stream_outputs WHERE slug='pre'), 'pre-pp', 'base', 1, 0, '{ts}', '{ts}'), \
         ((SELECT id FROM stream_outputs WHERE slug='pre'), 'pre-snv', 'base', 0, 0, '{ts}', '{ts}'), \
         ((SELECT id FROM stream_outputs WHERE slug='pre'), 'logo', 'overlay', 0, 1, '{ts}', '{ts}'); \
         UPDATE stream_outputs SET active_scene_id = \
         (SELECT id FROM stream_scenes WHERE name='pre-pp') WHERE slug='pre';"
    ))
    .await
    .unwrap();
    Migrator::up(&db, None).await.unwrap();
    let repo = super::Repository { db };
    let def = repo.load_output_def("pre").await.unwrap();
    assert_eq!(names(&def), vec!["pre-snv", "pre-pp", "logo"]);
    let state = repo.get_stream_show_state("pre").await.unwrap();
    assert_eq!(
        state.active_scene_id,
        def.scenes.iter().find(|s| s.name == "pre-pp").map(|s| s.id)
    );
    assert_eq!(state.active_overlay_ids.len(), 1);
    let presets = repo.list_stream_presets().await.unwrap();
    assert_eq!(presets.len(), 1);
    assert!(presets[0].is_active);
}

async fn rev(repo: &super::Repository, slug: &str) -> u64 {
    repo.get_stream_show_state(slug)
        .await
        .unwrap()
        .config_revision
}

#[tokio::test]
async fn writes_in_a_preset_not_on_air_leave_the_live_revision_alone() {
    let repo = repo().await;
    let snv = repo.active_stream_preset().await.unwrap();
    repo.create_stream_output("p-rev", "Rev").await.unwrap();
    let (base, _) = repo
        .create_stream_scene_in("p-rev", "pre", SceneKind::Base, None)
        .await
        .unwrap();
    let (overlay, _) = repo
        .create_stream_scene_in("p-rev", "logo", SceneKind::Overlay, None)
        .await
        .unwrap();
    repo.set_overlay_active("p-rev", overlay.id, true)
        .await
        .unwrap();
    let pp = repo.create_stream_preset("PP", Some(snv.id)).await.unwrap();
    let start = rev(&repo, "p-rev").await;

    // Fork + element edit + own scene + reorder in PP: nothing for the OBS page.
    let (copy, _) = repo.fork_stream_scene(pp.id, overlay.id).await.unwrap();
    repo.create_stream_element(copy.id, color("#abcdef"))
        .await
        .unwrap();
    let (own, _) = repo
        .create_stream_scene_in("p-rev", "pp-only", SceneKind::Base, Some(pp.id))
        .await
        .unwrap();
    repo.set_scene_order_in("p-rev", Some(pp.id), vec![own.id, base.id, copy.id])
        .await
        .unwrap();
    assert_eq!(rev(&repo, "p-rev").await, start);
    // The copy of an overlay that is on air is not on air itself.
    let state = repo.get_stream_show_state("p-rev").await.unwrap();
    assert_eq!(state.active_overlay_ids, vec![overlay.id]);
    // An edit of a scene the live preset shows still bumps.
    repo.create_stream_element(base.id, color("#000000"))
        .await
        .unwrap();
    assert_eq!(rev(&repo, "p-rev").await, start + 1);
}

/// Files are deleted by what these name.
#[tokio::test]
async fn every_playback_element_is_named_also_one_that_cannot_be_read() {
    let repo = repo().await;
    repo.create_stream_output("p-files", "Files").await.unwrap();
    let pp = repo.create_stream_preset("PP", None).await.unwrap();
    let playback = |uploaded: &str| StreamElementProps::Playback {
        files: PlaybackFiles {
            uploaded: vec![uploaded.repeat(16)],
            ..PlaybackFiles::default()
        },
        music: PlaybackMusic::default(),
        image_seconds: 5,
        muted: true,
        fit: ImageFit::Contain,
        frame: frame(),
        opacity: 1.0,
        content_transition: ContentTransition::default(),
    };
    for (preset, name) in [(None, "a"), (Some(pp.id), "b")] {
        let scene = repo.create_stream_scene_in("p-files", name, SceneKind::Base, preset);
        let scene = scene.await.unwrap().0.id;
        let element = repo.create_stream_element(scene, playback(name)).await;
        let element = element.unwrap().0.id;
        let stored = repo.stream_element_props(element).await.unwrap();
        assert_eq!(stored, Some(playback(name)));
        repo.create_stream_element(scene, color("#abcdef"))
            .await
            .unwrap();
    }
    let all = repo.playback_elements().await.unwrap();
    assert_eq!(all, [Some(playback("a")), Some(playback("b"))]);

    let raw = "UPDATE stream_elements SET props = '{}' WHERE props LIKE '%aaaa%'";
    repo.db.execute_unprepared(raw).await.unwrap();
    let all = repo.playback_elements().await.unwrap();
    assert_eq!(all, [None, Some(playback("b"))]);
    assert_eq!(repo.stream_element_props(i64::MAX).await.unwrap(), None);
}

#[tokio::test]
async fn shared_scenes_guard_names_reshare_and_report_who_links_them() {
    let repo = repo().await;
    let snv = repo.active_stream_preset().await.unwrap();
    repo.create_stream_output("p-guard", "Guard").await.unwrap();
    let (pre, _) = repo
        .create_stream_scene_in("p-guard", "pre", SceneKind::Base, None)
        .await
        .unwrap();
    let pp = repo.create_stream_preset("PP", Some(snv.id)).await.unwrap();
    let (own, _) = repo
        .create_stream_scene_in("p-guard", "pp-intro", SceneKind::Base, Some(pp.id))
        .await
        .unwrap();
    // Renaming SNV's scene to a name PP already shows is refused.
    assert!(conflict_of(repo.edit_stream_scene(pre.id, Some("PP-INTRO"), None).await).await);
    // SNV's scene says which preset links it.
    let def = repo.load_output_def("p-guard").await.unwrap();
    assert_eq!(def.scenes[0].shared_with, vec!["PP".to_string()]);
    let pp_def = repo
        .load_output_def_for("p-guard", Some(pp.id))
        .await
        .unwrap();
    assert!(pp_def.scenes.iter().all(|s| s.shared_with.is_empty()));

    // A copy that a third preset links cannot be dropped by "znova zdieľať".
    let (copy, _) = repo.fork_stream_scene(pp.id, pre.id).await.unwrap();
    let third = repo
        .create_stream_preset("Tretí", Some(pp.id))
        .await
        .unwrap();
    assert!(conflict_of(repo.reshare_stream_scene(pp.id, copy.id).await).await);
    repo.unlink_stream_scene(third.id, copy.id).await.unwrap();
    repo.reshare_stream_scene(pp.id, copy.id).await.unwrap();
    let names: Vec<String> = names(
        &repo
            .load_output_def_for("p-guard", Some(pp.id))
            .await
            .unwrap(),
    );
    assert_eq!(names, vec!["pre", "pp-intro"]);
    assert!(own.shared_from.is_none());
}

/// The def's `position` is the preset's own order (the reference), so a
/// reorder shows in it (CI run 46934860416: `stream-editor.spec.ts` read the
/// old scene column and saw no move).
#[tokio::test]
async fn the_def_position_is_the_presets_order() {
    let repo = repo().await;
    repo.create_stream_output("p-pos", "Pos").await.unwrap();
    let (a, _) = repo
        .create_stream_scene_in("p-pos", "a", SceneKind::Base, None)
        .await
        .unwrap();
    let (b, _) = repo
        .create_stream_scene_in("p-pos", "b", SceneKind::Base, None)
        .await
        .unwrap();
    repo.set_scene_order_in("p-pos", None, vec![b.id, a.id])
        .await
        .unwrap();
    let def = repo.load_output_def("p-pos").await.unwrap();
    let pos = |id: i64| def.scenes.iter().find(|s| s.id == id).map(|s| s.position);
    assert_eq!(pos(b.id), Some(0));
    assert_eq!(pos(a.id), Some(1));
}
