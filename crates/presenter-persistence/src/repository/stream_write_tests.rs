//! A write of the stream's graphics is whole, and it answers with what is
//! stored (#1142): the pages are told that and nothing is read once more.

use super::stream_on_air::StreamOutputNow;
use super::stream_tests::{as_repo_error, color, output, repo};
use super::util::RepositoryError;
use super::Repository;
use presenter_core::stream::SceneKind;
use sea_orm::ConnectionTrait;

const OUTPUT: &str = "writes-1142";

async fn revision(repo: &Repository) -> u64 {
    let shown = repo.get_stream_show_state(OUTPUT).await.unwrap();
    shown.config_revision
}

#[tokio::test]
async fn an_edit_of_an_output_is_one_change_or_none() {
    let repo = repo().await;
    let (made, _) = repo.create_stream_output(OUTPUT, "Output").await.unwrap();

    let (edited, on) = repo
        .edit_stream_output(
            OUTPUT,
            Some(" Other "),
            Some(250),
            Some(Some(0)),
            Some(Some(800)),
        )
        .await
        .unwrap();
    assert_eq!(edited.name, "Other");
    assert_eq!(edited.default_transition_ms, 250);
    assert_eq!(edited.base_transition_ms, Some(0));
    assert_eq!(edited.overlay_transition_ms, Some(800));
    assert_eq!(edited.config_revision, made.config_revision + 1);
    assert_eq!(on.shown.config_revision, edited.config_revision);

    // Whichever part is refused, the others are not stored either.
    let long = "x".repeat(101);
    let refused = [
        (Some(long.as_str()), Some(300), None, None),
        (Some("New"), Some(20_000), None, None),
        (Some("New"), Some(300), Some(Some(20_000)), None),
        (Some("New"), Some(300), Some(None), Some(Some(20_000))),
    ];
    for (name, default_ms, base_ms, overlay_ms) in refused {
        let refusal = repo
            .edit_stream_output(OUTPUT, name, default_ms, base_ms, overlay_ms)
            .await
            .unwrap_err();
        assert!(matches!(
            as_repo_error(&refusal),
            RepositoryError::Invalid(_)
        ));
        assert_eq!(output(&repo, OUTPUT).await, edited);
    }
}

#[tokio::test]
async fn an_edit_of_a_scene_is_one_change_or_none() {
    let repo = repo().await;
    repo.create_stream_output(OUTPUT, "Output").await.unwrap();
    let base = SceneKind::Base;
    let taken = repo.create_stream_scene_in(OUTPUT, "Taken", base, None);
    taken.await.unwrap();
    let made = repo.create_stream_scene_in(OUTPUT, "Scene", base, None);
    let scene = made.await.unwrap().0.id;

    let before = revision(&repo).await;
    let edited = repo.edit_stream_scene(scene, Some(" Other "), Some(Some(500)));
    let (edited, on) = edited.await.unwrap();
    assert_eq!(
        (edited.name.as_str(), edited.transition_ms),
        ("Other", Some(500))
    );
    assert_eq!(on.shown.config_revision, before + 1);

    let slow = repo.edit_stream_scene(scene, Some("New"), Some(Some(20_000)));
    slow.await.unwrap_err();
    let clash = repo.edit_stream_scene(scene, Some("taken"), Some(None));
    let clash = clash.await.unwrap_err();
    assert!(matches!(
        as_repo_error(&clash),
        RepositoryError::Conflict(_)
    ));
    let def = repo.load_output_def(OUTPUT).await.unwrap();
    let stored = def.scenes.iter().find(|one| one.id == scene).unwrap();
    assert_eq!(
        (stored.name.as_str(), stored.transition_ms),
        ("Other", Some(500))
    );
    assert_eq!(revision(&repo).await, before + 1);

    // Its transition alone, and back to the one its output has.
    let cleared = repo.edit_stream_scene(scene, None, Some(None));
    let (cleared, _) = cleared.await.unwrap();
    assert_eq!(
        (cleared.name.as_str(), cleared.transition_ms),
        ("Other", None)
    );
}

/// Its answer cannot be made, so nothing of the edit is stored either.
#[tokio::test]
async fn an_edit_of_a_scene_of_an_unknown_kind_is_not_stored() {
    let repo = repo().await;
    repo.create_stream_output(OUTPUT, "Output").await.unwrap();
    let made = repo.create_stream_scene_in(OUTPUT, "Scene", SceneKind::Base, None);
    let scene = made.await.unwrap().0.id;
    let of_tomorrow = format!("UPDATE stream_scenes SET kind = 'later' WHERE id = {scene}");
    repo.db.execute_unprepared(&of_tomorrow).await.unwrap();
    let before = revision(&repo).await;

    let edit = repo.edit_stream_scene(scene, Some("Other"), None).await;

    assert!(edit.is_err());
    assert_eq!(revision(&repo).await, before);
}

#[tokio::test]
async fn every_write_answers_with_what_is_stored() {
    let repo = repo().await;
    let is_stored = async |what: &str, on: StreamOutputNow| {
        let stored = repo.get_stream_show_state(OUTPUT).await.unwrap();
        assert_eq!((on.slug.as_str(), on.shown), (OUTPUT, stored), "{what}");
    };
    let made = repo.create_stream_output(OUTPUT, "Output").await.unwrap();
    is_stored("a new output", made.1).await;
    let (base, on) = repo
        .create_stream_scene_in(OUTPUT, "Base", SceneKind::Base, None)
        .await
        .unwrap();
    is_stored("a new scene", on).await;
    let (overlay, on) = repo
        .create_stream_scene_in(OUTPUT, "Overlay", SceneKind::Overlay, None)
        .await
        .unwrap();
    is_stored("a new overlay", on).await;
    let on = repo.set_active_scene(OUTPUT, Some(base.id)).await.unwrap();
    assert_eq!(on.shown.active_scene_id, Some(base.id));
    is_stored("the base scene on air", on).await;
    let on = repo.set_overlay_active(OUTPUT, overlay.id, true).await;
    let on = on.unwrap();
    assert_eq!(on.shown.active_overlay_ids, [overlay.id]);
    is_stored("an overlay on air", on).await;

    let (element, on) = repo
        .create_stream_element(base.id, color("#112233", 1.0))
        .await
        .unwrap();
    is_stored("a new element", on).await;
    let edited = repo.update_stream_element(element.id, color("#445566", 1.0));
    is_stored("an edited element", edited.await.unwrap().1).await;
    let ordered = repo.set_element_order(base.id, vec![element.id]);
    is_stored("ordered elements", ordered.await.unwrap()).await;
    let gone = repo.delete_stream_element(element.id).await.unwrap();
    is_stored("an element away", gone).await;

    let edited = repo.edit_stream_output(OUTPUT, Some("Other"), None, None, None);
    is_stored("an edited output", edited.await.unwrap().1).await;
    let edited = repo.edit_stream_scene(base.id, Some("Other"), None);
    is_stored("an edited scene", edited.await.unwrap().1).await;
    let ordered = repo.set_scene_order_in(OUTPUT, None, vec![overlay.id, base.id]);
    is_stored("ordered scenes", ordered.await.unwrap()).await;

    let active = repo.active_stream_preset().await.unwrap().id;
    let other = repo.create_stream_preset("Other", Some(active)).await;
    let other = other.unwrap().id;
    let (copy, on) = repo.fork_stream_scene(other, overlay.id).await.unwrap();
    is_stored("a copy of a scene", on).await;
    let on = repo.reshare_stream_scene(other, copy.id).await.unwrap();
    is_stored("a scene shared again", on).await;
    let on = repo.unlink_stream_scene(other, overlay.id).await.unwrap();
    is_stored("a scene taken from a preset", on).await;
    let (_, outputs) = repo.switch_stream_preset(other).await.unwrap();
    let on = outputs.into_iter().find(|on| on.slug == OUTPUT).unwrap();
    is_stored("another preset", on).await;

    let on = repo.clear_stream_output(OUTPUT).await.unwrap();
    assert_eq!(on.shown.active_scene_id, None);
    is_stored("a cleared output", on).await;
    let on = repo.delete_stream_scene(overlay.id).await.unwrap();
    is_stored("a scene away", on).await;
}
