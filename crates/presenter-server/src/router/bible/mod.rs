//! Bible feature: translation admin, browsing, broadcast/trigger endpoints,
//! slide resolution, and presentation CRUD. Split into per-concern
//! submodules (#590 — `router/bible.rs` crossed the 800-line warning cap) —
//! same pattern as `router/integrations/`: each submodule is a
//! self-contained handler group with `pub(crate)` items so `router.rs`'s
//! route table can reference them directly.

mod bookmark_folders;
pub(super) mod bookmarks;
pub(super) mod broadcast;
pub(super) mod browse;
pub(super) mod lookup;
#[cfg(test)]
mod lookup_tests;
pub(super) mod people;
pub(super) mod places;
#[cfg(test)]
mod presentation_order_tests;
pub(super) mod presentations;
#[cfg(test)]
mod repack_tests;
pub(super) mod resolve;
#[cfg(test)]
mod resolve_reference_tests;
pub(super) mod sermons;
pub(super) mod study;
pub(super) mod study_audio;
#[cfg(test)]
mod study_audio_tests;
pub(super) mod study_plan;
mod tapped;
pub(super) mod things;
pub(super) mod translations;
