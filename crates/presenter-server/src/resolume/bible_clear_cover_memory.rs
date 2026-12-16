//! #848: the `#bible-clear` covers a cover fade works on: the mapping's own
//! and the ones a host remembers across deck switches, a small set per layer
//! (third review).
//!
//! A deck switch keeps the old deck's cover PLAYING on its layer while
//! `/composition` lists only the new deck (#841), so later shows and hides
//! also fade remembered covers the mapping no longer lists. Which cover plays
//! on a layer is known only when a mapping is fetched: the operator can
//! trigger another one in Arena after that. On SNV every title sits on layer
//! 12, so "one cover per layer, replaced only by one seen playing" degenerated
//! into "remember only playing covers", and a title triggered after its deck's
//! fetch stayed over the verse after a switch back. So a layer keeps up to
//! [`REMEMBERED_PER_LAYER`] covers:
//!
//! - a fetch collapses each layer at most ONCE, to the covers it saw PLAYING
//!   there: Resolume plays one clip per layer, so the others are no longer
//!   visible. Its playing covers are remembered before its others
//!   ([`mapped_covers`] lists them first), all of them ([`remember_mapping`]),
//!   so the result never depends on the column order (#848 fourth review: a
//!   title left of the playing one was lost; fifth review: of two playing
//!   ones, the later column won);
//! - one that was not playing is added (each parameter once, the last seen
//!   last); at the cap the oldest that is not playing goes;
//! - a cover is kept on ONE layer: remembering it removes its parameter from
//!   every other layer (a layer inserted or deleted in Arena shifts every
//!   index).
//!
//! A remembered cover costs what a mapped one does: every clear shows it and
//! every verse hides it, one GET at the first step, then one PUT per 50 ms
//! step over the fixed 0.5 s cover fade (#987: ~10 PUTs, each on a fresh
//! connection, #808). Four titles plus a mapped one on another layer
//! are 5 PUTs per step, below the #841 Bible fade's 8. Fading a cover that
//! does not play is invisible. A title that drops out of the memory (a
//! collapse or the cap) keeps the level the last fade left it at in Arena (0
//! after a verse) until the next Bible push on its deck. That is visible when
//! the cap drops a title while it is at its base after a clear: triggered in
//! Arena before a deck switch, it stays over the next verse until a Bible
//! push on its own deck. The memory is reset with the host config, like
//! `TrackedOpacities`.

use super::bible_clear::bible_lane_clips;
use super::bible_clear_cover::CoverClip;
use super::clip_map::ClipMapping;
use std::collections::{HashMap, HashSet};

/// How many covers one layer remembers.
pub(super) const REMEMBERED_PER_LAYER: usize = 4;

/// The remembered covers per layer (1-based, as in
/// `/composition/layers/{n}`), the oldest first.
pub(super) type RememberedCovers = HashMap<usize, Vec<CoverClip>>;

/// Collapse the layer of `cover`, the first PLAYING cover a fetch lists on
/// it, to that cover alone: its parameter leaves every other layer, and the
/// covers remembered on its layer are no longer visible (see the module doc).
fn collapse_layer(remembered: &mut RememberedCovers, cover: CoverClip) {
    forget_remembered_cover(remembered, cover.param_id);
    remembered.insert(cover.layer, vec![cover]);
}

/// Add `cover` to its layer: each parameter once and on one layer, the last
/// seen last; at the cap the oldest that is not playing goes.
fn add_cover(remembered: &mut RememberedCovers, cover: CoverClip) {
    forget_remembered_cover(remembered, cover.param_id);
    let layer = remembered.entry(cover.layer).or_default();
    if layer.len() >= REMEMBERED_PER_LAYER {
        let oldest = layer.iter().position(|kept| !kept.connected).unwrap_or(0);
        layer.remove(oldest);
    }
    layer.push(cover);
}

/// Remember every cover `mapping` lists, as each fade scheduled with it does
/// (see the module doc). The fetch collapses each layer at most ONCE: its
/// playing covers come first ([`mapped_covers`]), the first one on a layer
/// collapses it ([`collapse_layer`]) and the others are added beside it
/// ([`add_cover`]), so all of them are kept in any column order (#848 fifth
/// review: the second one's collapse dropped the first, and the later column
/// won). Then the others are added.
pub(super) fn remember_mapping(remembered: &mut RememberedCovers, mapping: &ClipMapping) {
    let mut collapsed = HashSet::new();
    for cover in mapped_covers(mapping) {
        if cover.connected && collapsed.insert(cover.layer) {
            collapse_layer(remembered, cover);
        } else {
            add_cover(remembered, cover);
        }
    }
}

/// Stop remembering the cover with opacity parameter `param_id`, on every
/// layer.
pub(super) fn forget_remembered_cover(remembered: &mut RememberedCovers, param_id: i64) {
    remembered.retain(|_, layer| {
        layer.retain(|kept| kept.param_id != param_id);
        !layer.is_empty()
    });
}

/// #1087: forget every remembered cover `mapping` lists without the
/// `#bible-clear` tag: the operator renamed it, so it is no longer a cover. A
/// cover of another deck is not listed and stays. Returns the forgotten clip
/// ids.
pub(super) fn forget_untagged_covers(
    remembered: &mut RememberedCovers,
    mapping: &ClipMapping,
) -> Vec<i64> {
    let tagged: HashSet<i64> = mapping.bible_clear.iter().map(|t| t.clip_id).collect();
    let mut forgotten = Vec::new();
    remembered.retain(|_, layer| {
        layer.retain(|cover| {
            let renamed = mapping.lists_clip(cover.clip_id) && !tagged.contains(&cover.clip_id);
            if renamed {
                forgotten.push(cover.clip_id);
            }
            !renamed
        });
        !layer.is_empty()
    });
    forgotten
}

/// The opacity parameter ids of the mapping's Bible lane clips.
fn lane_params(mapping: &ClipMapping) -> HashSet<i64> {
    bible_lane_clips(mapping)
        .filter_map(|target| target.opacity)
        .map(|opacity| opacity.param_id)
        .collect()
}

/// The `#bible-clear` clips of `mapping` with an opacity parameter, each
/// once, none that is also a Bible lane clip (the lane owns its opacity).
/// The playing ones come first, the others in composition order (layer,
/// then column), so remembering them in this order ([`remember_mapping`])
/// never depends on the columns.
pub(super) fn mapped_covers(mapping: &ClipMapping) -> Vec<CoverClip> {
    let mut seen = lane_params(mapping);
    let mut covers: Vec<CoverClip> = mapping
        .bible_clear
        .iter()
        .filter_map(|target| {
            let opacity = target.opacity?;
            seen.insert(opacity.param_id).then_some(CoverClip {
                clip_id: target.clip_id,
                param_id: opacity.param_id,
                mapped_base: opacity.base,
                layer: target.layer,
                connected: target.connected,
                mapped: true,
            })
        })
        .collect();
    // A stable sort: the playing covers first, the rest keep their order.
    covers.sort_by_key(|cover| !cover.connected);
    covers
}

/// The covers a fade scheduled with `mapping` works on: the mapping's own
/// ([`mapped_covers`]), then each remembered cover the mapping no longer
/// lists (`mapped: false`), each once, none that is a Bible lane clip of the
/// mapping.
pub(super) fn cover_candidates(
    mapping: &ClipMapping,
    remembered: &RememberedCovers,
) -> Vec<CoverClip> {
    let mut covers = mapped_covers(mapping);
    let mut listed = lane_params(mapping);
    listed.extend(covers.iter().map(|cover| cover.param_id));
    let mut gone: Vec<CoverClip> = remembered
        .values()
        .flatten()
        .filter(|cover| listed.insert(cover.param_id))
        .map(|cover| CoverClip {
            mapped: false,
            ..*cover
        })
        .collect();
    gone.sort_unstable_by_key(|cover| cover.param_id);
    covers.extend(gone);
    covers
}
