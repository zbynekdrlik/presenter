//! #1087: a clip whose presenter tag the operator removed in Arena is no
//! longer Presenter's to drive (owner, PP 16.12.2026: "to sa nesmie diat ani
//! pri ostatnych markeroch ze ja si nejake vymazem a ty ich dalej riadis").
//!
//! Every kind is driven through the fetched mapping, so a removed tag ends it
//! at the next fetch, except the two memories that outlive a fetch on
//! purpose, because a deck switch keeps the old deck's clips playing while
//! `/composition` lists only the new deck: the #848 `#bible-clear` covers and
//! the #841 clips a verse connected. A deck switch takes those clips OUT of
//! the composition; a rename leaves them IN it, without the tag. So each
//! fetch forgets every remembered clip it lists untagged.

use super::bible_clear_cover_memory::forget_untagged_covers;
use super::clip_map::ClipMapping;
use super::driver::HostDriver;

impl HostDriver {
    /// Forget every remembered clip `mapping` lists without its tag. Called
    /// with every fetched mapping, before it is cached.
    pub(super) fn forget_untagged_clips(&mut self, mapping: &ClipMapping) {
        let covers = forget_untagged_covers(&mut self.cover.remembered, mapping);
        let connected = self.opacities.forget_untagged(mapping);
        if covers.is_empty() && connected.is_empty() {
            return;
        }
        tracing::info!(
            host = %self.config.host,
            covers = ?covers,
            connected = ?connected,
            "resolume: clips listed without their presenter tag are no longer driven (#1087)"
        );
    }
}
