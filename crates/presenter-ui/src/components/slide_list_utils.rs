use std::collections::HashMap;

use presenter_core::{resolve_sequence, Presentation, SlideId};

/// Format text with `<br>` for line breaks and highlight lines exceeding limit.
pub(super) fn format_multiline(text: &str, limit: u32) -> String {
    text.lines()
        .map(|line| {
            let escaped = html_escape(line);
            if limit > 0 && line.chars().count() as u32 > limit {
                format!("<span class=\"slide-too-long\">{escaped}</span>")
            } else {
                escaped
            }
        })
        .collect::<Vec<_>>()
        .join("<br>")
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(super) fn field_has_warning(text: &str, limit: u32) -> bool {
    limit > 0 && longest_line(text) > limit as usize
}

/// How many characters the longest line of `text` has.
pub(super) fn longest_line(text: &str) -> usize {
    let lines = text.lines().map(|line| line.chars().count());
    lines.max().unwrap_or(0)
}

/// The part of the song a slide belongs to, its own or the one before it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct GroupDisplay {
    /// The effective group badge text for the header pill; `None` suppresses
    /// the badge entirely — no group at all, or a "true blank" slide (empty
    /// main AND no explicit group, the #275 empty-bookend rule).
    pub badge_text: Option<String>,
    /// Whether the badge is the dimmed INHERITED variant vs. this slide's
    /// own explicit group.
    pub badge_inherited: bool,
    /// The Group input's placeholder (ghost text showing what group this
    /// slide would inherit) — empty when the slide has its own explicit
    /// group.
    pub edit_placeholder: String,
}

/// The part of every slide of the song.
pub(super) fn song_groups(song: &Presentation) -> HashMap<SlideId, GroupDisplay> {
    let mut before: Option<String> = None;
    let mut groups = HashMap::new();
    for (raw, resolved) in song.slides.iter().zip(resolve_sequence(&song.slides)) {
        let has_own = raw.content.group.is_some();
        let effective = resolved
            .effective_group
            .map(|group| group.name().to_string());
        let is_blank = resolved.main.value().is_empty() && !has_own;
        let group = GroupDisplay {
            badge_text: effective.clone().filter(|_| !is_blank),
            badge_inherited: effective.is_some() && effective == before,
            edit_placeholder: effective.clone().filter(|_| !has_own).unwrap_or_default(),
        };
        groups.insert(raw.id, group);
        before = effective;
    }
    groups
}

#[cfg(test)]
mod group_display_tests {
    use super::*;
    use presenter_core::{Slide, SlideContent, SlideGroup, SlideText};

    fn slide(main: &str, group: Option<&str>) -> Slide {
        Slide::new(
            0,
            SlideContent::new(
                SlideText::new(main).unwrap(),
                SlideText::new("").unwrap(),
                SlideText::new("").unwrap(),
                group.map(|g| SlideGroup::new(g.to_string())),
            ),
        )
    }

    fn presentation(mut slides: Vec<Slide>) -> Presentation {
        // `Presentation::new` requires unique `order` values; the `slide()`
        // helper above always builds with `order: 0`, so reindex here.
        for (i, s) in slides.iter_mut().enumerate() {
            s.order = i as u32;
        }
        Presentation::new("Test", slides).unwrap()
    }

    #[test]
    fn first_slide_with_explicit_group_is_not_inherited() {
        let pres = presentation(vec![slide("A", Some("Verse 1"))]);
        let display = song_groups(&pres)[&pres.slides[0].id].clone();
        assert_eq!(display.badge_text, Some("Verse 1".to_string()));
        assert!(!display.badge_inherited);
        assert_eq!(display.edit_placeholder, "");
    }

    #[test]
    fn following_slide_without_its_own_group_inherits_and_is_marked_inherited() {
        let pres = presentation(vec![slide("A", Some("Verse 1")), slide("B", None)]);
        let second_id = pres.slides[1].id;
        let display = song_groups(&pres)[&second_id].clone();
        assert_eq!(display.badge_text, Some("Verse 1".to_string()));
        assert!(display.badge_inherited);
        assert_eq!(
            display.edit_placeholder, "Verse 1",
            "an inheriting slide's placeholder shows what it would inherit"
        );
    }

    #[test]
    fn a_later_explicit_group_starts_a_new_non_inherited_section() {
        let pres = presentation(vec![
            slide("A", Some("Verse 1")),
            slide("B", None),
            slide("C", Some("Chorus")),
        ]);
        let third_id = pres.slides[2].id;
        let display = song_groups(&pres)[&third_id].clone();
        assert_eq!(display.badge_text, Some("Chorus".to_string()));
        assert!(!display.badge_inherited);
    }

    #[test]
    fn true_blank_bookend_slide_suppresses_the_badge_entirely() {
        // #275: an empty main AND no explicit group must render NO badge,
        // even though it would otherwise inherit the previous group.
        let pres = presentation(vec![slide("A", Some("Verse 1")), slide("", None)]);
        let blank_id = pres.slides[1].id;
        let display = song_groups(&pres)[&blank_id].clone();
        assert_eq!(display.badge_text, None);
    }

    #[test]
    fn editing_an_earlier_slides_group_cascades_forward_when_recomputed() {
        // #556 F2 regression shape: slide[0] gets a NEW explicit group after
        // slides[1..] were already rendered inheriting the OLD state. A
        // fresh `resolve_group_display` call (as the fine-grained closure
        // does on every `groups_version` bump) must reflect the new value
        // immediately, with no separate "re-render the whole list" step.
        let mut pres = presentation(vec![slide("A", None), slide("B", None), slide("C", None)]);
        // Simulate the save: slide[0] now carries an explicit group.
        pres.slides[0].content.group = Some(SlideGroup::new("Verse 1".to_string()));

        let second_id = pres.slides[1].id;
        let display = song_groups(&pres)[&second_id].clone();
        assert_eq!(display.badge_text, Some("Verse 1".to_string()));
        assert!(display.badge_inherited);
    }
}

/// Pure reorder: given a slide id list and a drag/target pair, returns the new
/// ordering, or `None` if the drag is a no-op (same id, missing ids).
///
/// Direction-based insertion: forward drags land AFTER the target, backward
/// drags land BEFORE. This guarantees every distinct drag visibly moves the
/// slide (the previous drop-position heuristic could be a no-op on forward
/// drags into a target's upper half).
pub(super) fn reorder_slide_ids<Id: Copy + PartialEq>(
    ids: Vec<Id>,
    dragged: Id,
    target: Id,
) -> Option<Vec<Id>> {
    if dragged == target {
        return None;
    }
    let drag_pos = ids.iter().position(|id| *id == dragged)?;
    let target_pos = ids.iter().position(|id| *id == target)?;
    let forward = drag_pos < target_pos;
    let mut new_ids = ids;
    new_ids.remove(drag_pos);
    // After removal, target_pos shifts down by 1 if the dragged slide was before it.
    let adjusted_target = if forward { target_pos - 1 } else { target_pos };
    let insert_idx = if forward {
        adjusted_target + 1
    } else {
        adjusted_target
    };
    new_ids.insert(insert_idx, dragged);
    Some(new_ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_line_over_limit_warns() {
        let long_line = "abcdefghijklmnopqrstuvwxyz0123456";
        assert_eq!(long_line.chars().count(), 33);
        assert!(field_has_warning(long_line, 32));
    }

    #[test]
    fn ascii_line_at_limit_does_not_warn() {
        let line = "abcdefghijklmnopqrstuvwxyz012345";
        assert_eq!(line.chars().count(), 32);
        assert!(!field_has_warning(line, 32));
    }

    #[test]
    fn diacritic_line_within_char_limit_does_not_warn() {
        let line = "Nad všetkých vyvyšený bude P";
        assert_eq!(line.chars().count(), 28);
        assert!(line.len() >= 32, "sanity: byte length meets or exceeds 32");
        assert!(
            !field_has_warning(line, 32),
            "28 visible chars must not warn at limit 32"
        );
    }

    #[test]
    fn diacritic_line_over_char_limit_warns() {
        let line = "Požehnaný kto prichádza v mene P";
        assert_eq!(line.chars().count(), 32);
        assert!(!field_has_warning(line, 32));

        let longer = format!("{line}a");
        assert_eq!(longer.chars().count(), 33);
        assert!(field_has_warning(&longer, 32));
    }

    #[test]
    fn format_multiline_does_not_wrap_diacritic_line_under_limit() {
        let line = "Nad všetkých vyvyšený bude P";
        let html = format_multiline(line, 32);
        assert!(
            !html.contains("slide-too-long"),
            "28-char diacritic line should not be wrapped, got: {html}"
        );
    }

    #[test]
    fn format_multiline_wraps_ascii_line_over_limit() {
        let line = "abcdefghijklmnopqrstuvwxyz0123456";
        let html = format_multiline(line, 32);
        assert!(
            html.contains("slide-too-long"),
            "33-char ASCII line should be wrapped, got: {html}"
        );
    }

    #[test]
    fn the_longest_line_is_counted_in_characters() {
        assert_eq!(longest_line(""), 0);
        assert_eq!(longest_line("Dvíham hlas,\nžltý kôň"), 12);
    }

    #[test]
    fn zero_limit_disables_warnings() {
        let long = "abcdefghijklmnopqrstuvwxyz0123456";
        assert!(!field_has_warning(long, 0));
    }

    fn ids(items: &[&'static str]) -> Vec<&'static str> {
        items.to_vec()
    }

    #[test]
    fn reorder_forward_drag_lands_after_target() {
        // Drag "a" (pos 0) onto "d" (pos 3) → "a" ends up at pos 3.
        let result = reorder_slide_ids(ids(&["a", "b", "c", "d", "e"]), "a", "d").unwrap();
        assert_eq!(result, ids(&["b", "c", "d", "a", "e"]));
    }

    #[test]
    fn reorder_backward_drag_lands_on_target_position() {
        // Drag "d" (pos 3) onto "a" (pos 0) → "d" ends up at pos 0.
        let result = reorder_slide_ids(ids(&["a", "b", "c", "d", "e"]), "d", "a").unwrap();
        assert_eq!(result, ids(&["d", "a", "b", "c", "e"]));
    }

    #[test]
    fn reorder_adjacent_forward_swap() {
        // Drag "b" onto "c" → "b" and "c" swap.
        let result = reorder_slide_ids(ids(&["a", "b", "c", "d"]), "b", "c").unwrap();
        assert_eq!(result, ids(&["a", "c", "b", "d"]));
    }

    #[test]
    fn reorder_adjacent_backward_swap() {
        // Drag "c" onto "b" → "c" and "b" swap.
        let result = reorder_slide_ids(ids(&["a", "b", "c", "d"]), "c", "b").unwrap();
        assert_eq!(result, ids(&["a", "c", "b", "d"]));
    }

    #[test]
    fn reorder_same_id_returns_none() {
        assert!(reorder_slide_ids(ids(&["a", "b"]), "a", "a").is_none());
    }

    #[test]
    fn reorder_missing_dragged_returns_none() {
        assert!(reorder_slide_ids(ids(&["a", "b"]), "z", "a").is_none());
    }

    #[test]
    fn reorder_missing_target_returns_none() {
        assert!(reorder_slide_ids(ids(&["a", "b"]), "a", "z").is_none());
    }

    #[test]
    fn reorder_preserves_length() {
        let result = reorder_slide_ids(ids(&["a", "b", "c", "d", "e"]), "a", "e").unwrap();
        assert_eq!(result.len(), 5);
    }
}

/// A pointer that travelled more than this between press and click was a
/// scroll or a drag, never a tap (#850 §6.5).
const TAP_SLOP_PX: i32 = 10;

/// Whether a press at `from` and a click at `to` are too far apart for a tap.
pub(super) fn moved_past_tap(from: (i32, i32), to: (i32, i32)) -> bool {
    let (dx, dy) = (
        i64::from(to.0) - i64::from(from.0),
        i64::from(to.1) - i64::from(from.1),
    );
    dx * dx + dy * dy > i64::from(TAP_SLOP_PX * TAP_SLOP_PX)
}

#[cfg(test)]
mod tap_tests {
    use super::moved_past_tap;

    #[test]
    fn up_to_ten_pixels_is_still_a_tap_and_more_is_a_scroll() {
        assert!(!moved_past_tap((100, 100), (100, 100)));
        assert!(!moved_past_tap((100, 100), (106, 108)));
        assert!(!moved_past_tap((100, 100), (100, 110)));
        assert!(moved_past_tap((100, 100), (100, 111)));
        assert!(moved_past_tap((100, 100), (100, 40)));
        assert!(moved_past_tap((0, 0), (-8, 8)));
    }
}
