//! Stream-graphics output-page components (#709, epic #718; lyrics + verse #710;
//! their one-block crossfade #863).
//!
//! `SceneRender` maps a scene's elements (already ordered by `z_order` in the
//! def) to per-kind components: IMAGE + COUNTDOWN (#709) and LYRICS + VERSE
//! (#710). Lyrics + verse bind to the EXISTING worship-stage and Bible live
//! events (no new content pipeline); an element with no active content renders
//! nothing, so the transparent output stays clean for a scene that mixes kinds.

mod codecs;
mod content_layers;
pub mod draft_preview;
pub mod element_color;
pub mod element_countdown;
pub mod element_image;
pub mod element_lower_third;
pub mod element_lyrics;
pub mod element_playback;
pub mod element_verse;
pub mod fonts;
pub mod kept_films;
pub mod music;
pub mod nameplate_preview;
mod playback_model;
pub mod playlist;
pub mod scene_render;
pub mod style;
mod text_block;
pub mod transition;

use leptos::prelude::*;
use presenter_core::ActiveNameplate;

use crate::state::on_now::OnNow;

/// What the elements of a scene show, provided by `pages::stream_output`.
#[derive(Clone, Copy)]
pub struct StreamContext {
    /// The countdown reads its timers, the lyrics its last text, the verse its
    /// verse.
    pub on_now: OnNow,
    /// Bumped every 250 ms, so that the countdown goes on smoothly between two
    /// messages of the server.
    pub now_ms: RwSignal<f64>,
    /// #779: the plate on air of this output (`None` = idle).
    pub nameplate: Signal<Option<ActiveNameplate>>,
}
