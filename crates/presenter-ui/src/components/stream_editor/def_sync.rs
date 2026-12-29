//! Keeping the editor's local `def` consistent with the operator's own writes
//! (#787 reopen). Pure + host-tested; `mod.rs` wires it into `reload_def` and
//! `save_props`.
//!
//! Three rules:
//! - A def response never replaces a def with a NEWER `config_revision` for
//!   the same output (a refetch started before a write can land after the
//!   write's own refetch).
//! - A successful element PATCH is applied to the local def at once, so the
//!   draft stops reading as "dirty" the moment the save succeeded — not only
//!   after the follow-up refetch lands (a click in between would otherwise
//!   hit the unsaved-changes question about edits that are already saved).
//!   The local `config_revision` is then at least one more than it was when the
//!   PATCH was sent: the server's is too, so a GET that started BEFORE the
//!   PATCH (same old revision) can no longer roll the applied save back, while
//!   the save's own refetch still installs. It is not one more than NOW: the def
//!   with the save may have come before the answer, and then the next change of
//!   another editor would be taken for an old one (#1142).
//! - What nobody changed here follows what is stored ([`follow`], #1142): two
//!   people can work on one element, and a save sends all its values.

use presenter_core::{StreamElementDef, StreamElementProps, StreamOutputDef};
use serde_json::Value;

/// Whether `incoming` may replace `current`. `None` (nothing loaded, or just
/// cleared by an output switch) always accepts; a different output (slug or
/// row id — e.g. deleted + recreated, whose revision restarts at 0) always
/// accepts; the same output accepts only a revision that is not older.
pub fn should_install(current: Option<&StreamOutputDef>, incoming: &StreamOutputDef) -> bool {
    match current {
        None => true,
        Some(cur)
            if cur.slug != incoming.slug
                || cur.id != incoming.id
                || cur.preset_id != incoming.preset_id =>
        {
            true
        }
        Some(cur) => incoming.config_revision >= cur.config_revision,
    }
}

/// Replace the element with `saved.id` in `def` by the server's saved copy.
/// `sent_at` is the `config_revision` when it was sent (see the module docs).
/// Returns whether the element was found; an unknown element leaves the def
/// untouched.
pub fn apply_saved_element(
    def: &mut StreamOutputDef,
    saved: &StreamElementDef,
    sent_at: u64,
) -> bool {
    for scene in &mut def.scenes {
        if let Some(el) = scene.elements.iter_mut().find(|e| e.id == saved.id) {
            *el = saved.clone();
            def.config_revision = def.config_revision.max(sent_at.saturating_add(1));
            return true;
        }
    }
    false
}

/// The draft of an element that `was` stored and is `now` stored otherwise: a
/// value that is still the one that was stored takes the new one, a value that
/// was changed here stays.
pub fn follow(
    draft: &StreamElementProps,
    was: &StreamElementProps,
    now: &StreamElementProps,
) -> StreamElementProps {
    if draft == was {
        return now.clone();
    }
    let merged = (|| {
        let [draft, was, now] = [draft, was, now].map(|props| serde_json::to_value(props).ok());
        serde_json::from_value(follow_value(draft.as_ref(), was.as_ref(), now.as_ref())?).ok()
    })();
    merged.unwrap_or_else(|| draft.clone())
}

fn follow_value(draft: Option<&Value>, was: Option<&Value>, now: Option<&Value>) -> Option<Value> {
    if draft == was {
        return now.cloned();
    }
    let (Some(Value::Object(ours)), Some(Value::Object(old)), Some(Value::Object(theirs))) =
        (draft, was, now)
    else {
        return draft.cloned();
    };
    let names = ours.keys().chain(theirs.keys());
    let values = names.filter_map(|name| {
        let value = follow_value(ours.get(name), old.get(name), theirs.get(name))?;
        Some((name.clone(), value))
    });
    Some(Value::Object(values.collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::stream_editor::props_access::{default_element_props, with_frame_mut};
    use presenter_core::{SceneKind, StreamSceneDef};

    fn element(id: i64) -> StreamElementDef {
        StreamElementDef {
            id,
            z_order: 0,
            props: default_element_props("color"),
        }
    }

    fn def(slug: &str, revision: u64) -> StreamOutputDef {
        StreamOutputDef {
            id: 1,
            slug: slug.to_string(),
            name: slug.to_string(),
            default_transition_ms: 0,
            base_transition_ms: None,
            overlay_transition_ms: None,
            active_scene_id: None,
            config_revision: revision,
            scenes: vec![StreamSceneDef {
                id: 10,
                name: "S".to_string(),
                kind: SceneKind::Base,
                position: 0,
                is_active: false,
                transition_ms: None,
                elements: vec![element(100), element(101)],
                shared_from: None,
                forked_from_scene_id: None,
                shared_with: Vec::new(),
            }],
            preset_id: None,
        }
    }

    #[test]
    fn another_preset_of_the_same_output_always_installs() {
        let mut current = def("stream", 5);
        current.preset_id = Some(1);
        let mut other = def("stream", 2);
        other.preset_id = Some(2);
        assert!(should_install(Some(&current), &other));
        other.preset_id = Some(1);
        assert!(!should_install(Some(&current), &other));
    }

    #[test]
    fn installs_into_an_empty_editor() {
        assert!(should_install(None, &def("stream", 0)));
    }

    #[test]
    fn an_older_revision_never_replaces_a_newer_def() {
        let cur = def("stream", 7);
        assert!(!should_install(Some(&cur), &def("stream", 6)));
    }

    #[test]
    fn same_or_newer_revision_installs() {
        let cur = def("stream", 7);
        assert!(should_install(Some(&cur), &def("stream", 7)));
        assert!(should_install(Some(&cur), &def("stream", 8)));
    }

    #[test]
    fn another_output_installs_regardless_of_revision() {
        let cur = def("stream", 7);
        assert!(should_install(Some(&cur), &def("timer", 1)));
    }

    #[test]
    fn a_recreated_output_with_a_reset_revision_installs() {
        let cur = def("stream", 7);
        let mut recreated = def("stream", 0);
        recreated.id = 2;
        assert!(should_install(Some(&cur), &recreated));
    }

    #[test]
    fn after_a_local_save_a_pre_save_refetch_is_rejected_but_the_save_refetch_installs() {
        let mut local = def("stream", 5);
        let mut saved = element(101);
        with_frame_mut(&mut saved.props, |f| f.x_pct = 60.0);
        assert!(apply_saved_element(&mut local, &saved, 5));
        // A GET that started before the PATCH committed still says revision 5.
        assert!(!should_install(Some(&local), &def("stream", 5)));
        // The save's own refetch sees the bumped server revision.
        assert!(should_install(Some(&local), &def("stream", 6)));
    }

    #[test]
    fn a_saved_element_replaces_only_its_own_row() {
        let mut d = def("stream", 3);
        let mut saved = element(101);
        with_frame_mut(&mut saved.props, |f| f.x_pct = 60.0);
        assert!(apply_saved_element(&mut d, &saved, 3));
        assert_eq!(d.scenes[0].elements[1], saved);
        assert_eq!(d.scenes[0].elements[0], element(100));
        assert_eq!(d.config_revision, 4);
    }

    #[test]
    fn an_unknown_element_leaves_the_def_unchanged() {
        let mut d = def("stream", 3);
        let before = d.clone();
        assert!(!apply_saved_element(&mut d, &element(999), 3));
        assert_eq!(d, before);
    }

    #[test]
    fn a_save_whose_def_came_first_does_not_hide_the_next_change() {
        // Sent at 5; the def with it (6) is here before the answer is.
        let mut local = def("stream", 6);
        assert!(apply_saved_element(&mut local, &element(101), 5));
        assert_eq!(local.config_revision, 6);
    }

    /// A colour with a frame.
    fn colour(color: &str, x_pct: f32, y_pct: f32) -> StreamElementProps {
        let mut props = default_element_props("color");
        if let StreamElementProps::Color { color: of, .. } = &mut props {
            *of = color.to_string();
        }
        with_frame_mut(&mut props, |f| {
            f.x_pct = x_pct;
            f.y_pct = y_pct;
        });
        props
    }

    #[test]
    fn values_that_nobody_changed_here_follow_what_is_stored() {
        let was = colour("#111111", 5.0, 5.0);
        let now = colour("#222222", 5.0, 9.0);
        assert_eq!(follow(&was, &was, &now), now);
    }

    #[test]
    fn a_value_that_was_changed_here_stays_and_the_others_follow() {
        let was = colour("#111111", 5.0, 5.0);
        let draft = colour("#111111", 30.0, 5.0);
        let now = colour("#222222", 7.0, 9.0);
        assert_eq!(follow(&draft, &was, &now), colour("#222222", 30.0, 9.0));
        // What was stored is what is written here: nothing is unsaved any more.
        assert_eq!(follow(&draft, &was, &draft), draft);
    }
}
