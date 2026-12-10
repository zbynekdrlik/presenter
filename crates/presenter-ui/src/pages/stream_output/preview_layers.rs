//! Which scenes the output page puts on its canvas (pure, host-tested).
//!
//! A production output shows the live show-state: the active base + the active
//! overlays. The editor's preview iframe (`?preview=1`) forces a scene through
//! `scene=<id>` (the scene being edited, #715) and optionally an overlay set
//! through `overlays=<id,id>` (the Menovky preview, #829).

use presenter_core::{SceneKind, StreamOutputDef, StreamSceneDef};

/// What the URL forces in preview mode (`None` / `None` on a production page).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct PreviewForce {
    pub scene: Option<i64>,
    pub overlays: Option<Vec<i64>>,
}

/// The base scene and the overlay scenes (bottom to top) to render.
///
/// `scene=` is resolved by the scene's KIND (#1071): a base scene replaces the
/// live base; an overlay scene is added on TOP of the overlays (live or forced),
/// over the live base. Before #1071 an overlay scene forced through `scene=`
/// matched no base, so the preview of an off-air overlay showed only what was
/// on air (the owner saw his nameplate, never the scene he edited). A forced id
/// the def does not hold falls back to the live state.
pub(super) fn layer_scenes(
    def: &StreamOutputDef,
    force: &PreviewForce,
    live_base: Option<i64>,
    live_overlays: &[i64],
) -> (Option<StreamSceneDef>, Vec<StreamSceneDef>) {
    let forced = force
        .scene
        .and_then(|id| def.scenes.iter().find(|s| s.id == id));
    let mut overlay_ids: Vec<i64> = force
        .overlays
        .clone()
        .unwrap_or_else(|| live_overlays.to_vec());
    let base_id = match forced {
        Some(s) if s.kind == SceneKind::Base => Some(s.id),
        Some(s) => {
            overlay_ids.retain(|id| *id != s.id);
            overlay_ids.push(s.id);
            live_base
        }
        None => live_base,
    };
    let base = base_id.and_then(|id| scene_of_kind(def, id, SceneKind::Base));
    let overlays = overlay_ids
        .iter()
        .filter_map(|id| scene_of_kind(def, *id, SceneKind::Overlay))
        .collect();
    (base, overlays)
}

/// The overlay scene the preview forces on top (`scene=` naming an overlay),
/// when [`layer_scenes`] put it there.
pub(super) fn forced_top_overlay(force: &PreviewForce, overlays: &[StreamSceneDef]) -> Option<i64> {
    let top = overlays.last()?.id;
    (force.scene == Some(top)).then_some(top)
}

/// Move the (non-leaving) layer of scene `top` to the end of the list = the top
/// of the stack. Untouched when it is already last, so a reconcile that changed
/// nothing never re-inserts a DOM node. `key` reads `(scene id, leaving)`.
pub(super) fn move_overlay_to_top<T>(
    layers: &mut Vec<T>,
    top: i64,
    key: impl Fn(&T) -> (i64, bool),
) {
    let Some(pos) = layers.iter().position(|l| key(l) == (top, false)) else {
        return;
    };
    if pos + 1 != layers.len() {
        let layer = layers.remove(pos);
        layers.push(layer);
    }
}

fn scene_of_kind(def: &StreamOutputDef, id: i64, kind: SceneKind) -> Option<StreamSceneDef> {
    def.scenes
        .iter()
        .find(|s| s.id == id && s.kind == kind)
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(id: i64, kind: SceneKind) -> StreamSceneDef {
        StreamSceneDef {
            id,
            name: format!("scene-{id}"),
            kind,
            position: 0,
            is_active: false,
            transition_ms: None,
            elements: Vec::new(),
            shared_from: None,
            forked_from_scene_id: None,
            shared_with: Vec::new(),
        }
    }

    /// The SNV shape of #1071: base 11 on air, overlay 12 'ucet' off air,
    /// overlay 19 'Menovky' on air.
    fn snv_def() -> StreamOutputDef {
        StreamOutputDef {
            id: 1,
            slug: "stream".to_string(),
            name: "Strih".to_string(),
            default_transition_ms: 300,
            base_transition_ms: None,
            overlay_transition_ms: None,
            active_scene_id: Some(11),
            config_revision: 1,
            scenes: vec![
                scene(14, SceneKind::Base),
                scene(11, SceneKind::Base),
                scene(12, SceneKind::Overlay),
                scene(19, SceneKind::Overlay),
            ],
            preset_id: None,
        }
    }

    fn ids(layers: &(Option<StreamSceneDef>, Vec<StreamSceneDef>)) -> (Option<i64>, Vec<i64>) {
        (
            layers.0.as_ref().map(|s| s.id),
            layers.1.iter().map(|s| s.id).collect(),
        )
    }

    #[test]
    fn production_shows_the_live_state() {
        let got = layer_scenes(&snv_def(), &PreviewForce::default(), Some(11), &[19]);
        assert_eq!(ids(&got), (Some(11), vec![19]));
    }

    #[test]
    fn a_forced_base_replaces_the_live_base() {
        let force = PreviewForce {
            scene: Some(14),
            overlays: None,
        };
        let got = layer_scenes(&snv_def(), &force, Some(11), &[19]);
        assert_eq!(ids(&got), (Some(14), vec![19]));
    }

    /// #1071: the editor previews an OFF-AIR overlay scene through `scene=`.
    /// It must be on the canvas (on top), over what the output shows live.
    #[test]
    fn a_forced_overlay_scene_is_shown_over_the_live_state() {
        let force = PreviewForce {
            scene: Some(12),
            overlays: None,
        };
        let got = layer_scenes(&snv_def(), &force, Some(11), &[19]);
        assert_eq!(ids(&got), (Some(11), vec![19, 12]));
    }

    /// An overlay scene that is already on air is not shown twice, and goes on
    /// top so the edited scene is never hidden under another overlay.
    #[test]
    fn a_forced_overlay_already_on_air_is_shown_once_on_top() {
        let force = PreviewForce {
            scene: Some(19),
            overlays: None,
        };
        let got = layer_scenes(&snv_def(), &force, Some(11), &[19, 12]);
        assert_eq!(ids(&got), (Some(11), vec![12, 19]));
    }

    /// The Menovky preview forces its overlay set; a forced overlay scene joins it.
    #[test]
    fn forced_overlays_replace_the_live_ones() {
        let force = PreviewForce {
            scene: None,
            overlays: Some(vec![19]),
        };
        let got = layer_scenes(&snv_def(), &force, Some(11), &[12]);
        assert_eq!(ids(&got), (Some(11), vec![19]));
        let force = PreviewForce {
            scene: Some(12),
            overlays: Some(vec![19]),
        };
        let got = layer_scenes(&snv_def(), &force, Some(11), &[]);
        assert_eq!(ids(&got), (Some(11), vec![19, 12]));
    }

    /// Review finding: an overlay turned on live while the preview of an
    /// overlay scene runs must not cover the scene being edited.
    #[test]
    fn the_edited_overlay_is_moved_back_on_top() {
        let force = PreviewForce {
            scene: Some(12),
            overlays: None,
        };
        let (_, overlays) = layer_scenes(&snv_def(), &force, Some(11), &[19]);
        assert_eq!(forced_top_overlay(&force, &overlays), Some(12));
        assert_eq!(
            forced_top_overlay(&PreviewForce::default(), &overlays),
            None
        );

        // (scene id, leaving): base 11, the edited 12, then 19 pushed later.
        let mut layers = vec![(11, false), (12, false), (19, false)];
        move_overlay_to_top(&mut layers, 12, |l| *l);
        assert_eq!(layers, vec![(11, false), (19, false), (12, false)]);
        // Already on top: nothing moves. A leaving copy is never the one moved.
        move_overlay_to_top(&mut layers, 12, |l| *l);
        assert_eq!(layers, vec![(11, false), (19, false), (12, false)]);
        let mut layers = vec![(12, true), (19, false)];
        move_overlay_to_top(&mut layers, 12, |l| *l);
        assert_eq!(layers, vec![(12, true), (19, false)]);
    }

    #[test]
    fn an_unknown_forced_scene_falls_back_to_the_live_state() {
        let force = PreviewForce {
            scene: Some(999),
            overlays: None,
        };
        let got = layer_scenes(&snv_def(), &force, Some(11), &[19]);
        assert_eq!(ids(&got), (Some(11), vec![19]));
    }
}
