//! The operator's line. What is on goes into `AppContext::on_now`; here is what
//! else the operator does when something happens on the stage or a list changes.

use leptos::prelude::*;
use presenter_core::LiveEvent;

use crate::components::stage_follow::{on_stage_song, StagePlace};
use crate::live;
use crate::state::app_context::AppContext;
use crate::state::on_now::CAMERA_CREW;
use crate::state::operator::OperatorState;
use crate::state::saves::run::again;
use crate::state::slide_saves::SlideSaves;

/// Open the line for as long as the page lives.
pub(super) fn listen(ctx: AppContext, op: OperatorState) {
    let line = live::events("operator", move |event| take(ctx, op, &event));
    let is_connected = line.is_connected();
    Effect::new(move |_| ctx.ws_connected.set(is_connected.get()));
    // The lists are no part of what is told when the line opens, so each new one
    // reads them again: nobody told of a change while there was none (#574). The
    // first one too, or a server restarted during the first load would leave
    // them empty for good.
    let connects = line.connects();
    Effect::new(move |_| {
        if connects.get() > 0 {
            ctx.bible_presentations_version.update(|v| *v += 1);
            ctx.nameplates_version.update(|v| *v += 1);
            again(SlideSaves { ctx, op }, "the server is back");
            leptos::task::spawn_local(async move { ctx.catalog.read_again().await });
            leptos::task::spawn_local(ctx.read_layouts());
        }
    });
}

fn take(ctx: AppContext, op: OperatorState, event: &LiveEvent) {
    let before = ctx
        .on_now
        .song
        .with_untracked(|s| s.as_ref().map(StagePlace::of));
    ctx.on_now.take(event);
    match event {
        LiveEvent::Stage { snapshot } if snapshot.layout.code == CAMERA_CREW => {
            on_stage_song(ctx, op, before, snapshot);
        }
        LiveEvent::BibleSlidesChanged { .. } => {
            ctx.bible_presentations_version.update(|v| *v += 1);
        }
        LiveEvent::StreamNameplatesChanged { .. } => {
            ctx.nameplates_version.update(|v| *v += 1);
        }
        _ => {}
    }
}
