//! The soft start and end of a reading-plan range (#1067, owner 10.12.2026:
//! "nejaký fadeout by mohol byť aby to tak tvrdo nerezalo v ušiach").
//!
//! The element's `volume` is ignored on iOS, so the gain is Web Audio: the ONE
//! `<audio>` element feeds a `MediaElementAudioSourceNode` → `GainNode` →
//! the speakers. Created only inside a tap that starts a plan day (an
//! `AudioContext` made outside a gesture starts suspended, and an element
//! routed into a suspended context is silent); a browser without
//! `AudioContext` (iOS 12 has only the prefixed one) simply plays with no
//! fade. Once routed, the element plays through the context for the page's
//! life, so every later play (the reader's too) resumes a suspended context
//! and opens the gain fully.

use leptos::prelude::*;
use web_sys::{AudioContext, AudioContextState, GainNode, HtmlMediaElement};

use super::super::Study;
use crate::state::study_audio::{fade_in_needed, fade_out_window, FADE_SECONDS};

/// The page's gain: the context and its gain node.
pub(in crate::pages::study) struct Fade {
    context: AudioContext,
    gain: GainNode,
}

/// Inside the tap: route the element through a gain once per page.
pub(super) fn install(s: Study, media: &HtmlMediaElement) {
    if s.audio.fade.with_value(Option::is_some) {
        resume(s);
        return;
    }
    let Some(fade) = build(media) else {
        return;
    };
    let _ = media.set_attribute("data-fade", "on");
    s.audio.fade.set_value(Some(fade));
    resume(s);
}

fn build(media: &HtmlMediaElement) -> Option<Fade> {
    let context = AudioContext::new().ok()?;
    let source = context.create_media_element_source(media).ok()?;
    let gain = context.create_gain().ok()?;
    source.connect_with_audio_node(&gain).ok()?;
    gain.connect_with_audio_node(&context.destination()).ok()?;
    Some(Fade { context, gain })
}

/// A context the system suspended (another app's audio, a lock) is asked to
/// run again before a play; its promise is awaited (no unhandled rejection).
pub(super) fn resume(s: Study) {
    let promise = s.audio.fade.with_value(|fade| {
        let fade = fade.as_ref()?;
        (fade.context.state() != AudioContextState::Running)
            .then(|| fade.context.resume().ok())
            .flatten()
    });
    if let Some(promise) = promise {
        leptos::task::spawn_local(async move {
            let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
        });
    }
}

/// A range is about to start: nothing is heard until its fade in.
pub(super) fn silence(s: Study) {
    s.audio.fade.with_value(|fade| {
        if let Some(fade) = fade {
            let now = fade.context.current_time();
            let param = fade.gain.gain();
            let _ = param.cancel_scheduled_values(now);
            let _ = param.set_value_at_time(0.0, now);
        }
    });
}

/// The element started playing: a range's start fades in, anything else
/// (a resume after a pause, the reader's chapter) is at full gain.
pub(super) fn on_playing(s: Study, media: &HtmlMediaElement) {
    let ranged = s.audio.playlist.with_untracked(Option::is_some);
    let ramp = fade_in_needed(ranged, media.current_time());
    s.audio.fade_armed.set_value(false);
    s.audio.fade.with_value(|fade| {
        let Some(fade) = fade else {
            return;
        };
        let now = fade.context.current_time();
        let param = fade.gain.gain();
        let _ = param.cancel_scheduled_values(now);
        if ramp {
            let _ = param.set_value_at_time(0.0, now);
            let _ = param.linear_ramp_to_value_at_time(1.0, now + FADE_SECONDS);
        } else {
            let _ = param.set_value_at_time(1.0, now);
        }
    });
}

/// The range ends `wall` seconds from now: the gain reaches 0 with it.
pub(super) fn fade_out(s: Study, wall: f64) {
    s.audio.fade.with_value(|fade| {
        let Some(fade) = fade else {
            return;
        };
        let now = fade.context.current_time();
        let (begin, end) = fade_out_window(now, wall);
        let param = fade.gain.gain();
        let _ = param.cancel_scheduled_values(now);
        let _ = param.set_value_at_time(1.0, begin);
        let _ = param.linear_ramp_to_value_at_time(0.0, end);
    });
}
