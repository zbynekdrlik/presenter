use leptos::prelude::*;

use crate::components::stage::ndi_video::NdiVideo;
use crate::components::stage::{ndi_overlay_kind, ndi_status_text, NdiOverlayKind};
use crate::state::stage::StageContext;
use crate::utils::autofit::autofit_effect;

const TIMER_MAX_FONT: f64 = 300.0;

#[component]
pub fn TimerLayout() -> impl IntoView {
    let ctx = use_context::<StageContext>().expect("StageContext not provided");
    let on_now = ctx.on_now;
    let ndi_active = ctx.ndi_active;
    let ndi_active_source_id = ctx.ndi_active_source_id;
    let ndi_status = ctx.ndi_status;

    let timer_ref = NodeRef::<leptos::html::Div>::new();

    let timer_text = move || {
        on_now
            .timers_overview()
            .map(|timers| {
                presenter_core::format_countdown(timers.countdown_to_start.seconds_remaining)
            })
            .unwrap_or_else(|| "00:00".to_string())
    };

    autofit_effect(timer_ref, TIMER_MAX_FONT, timer_text);

    // De-duplicate via Memo: see ndi_fullscreen.rs for the full rationale.
    let active_source = Memo::new(move |_| ndi_active_source_id.get());

    view! {
        <div class="stage-container" data-layout="timer">
            <Show when=move || ndi_active.get()>
                {move || {
                    active_source.get().map(|source_id| view! {
                        <NdiVideo
                            source_id=source_id
                            class="stage-timer__ndi"
                        />
                    })
                }}
            </Show>

            // #448: the NDI video here is a BACKGROUND behind the timer, so a
            // neutral (off/silent or connecting) source shows NOTHING over the
            // timer — only a GENUINE failure surfaces the red overlay. Routed
            // through `ndi_overlay_kind` so the off/silent `no-signal` state is
            // not painted red, consistent with the ndi-fullscreen layout.
            <Show when=move || ndi_overlay_kind(&ndi_status.get()) == NdiOverlayKind::Error>
                <div class="stage-timer__overlay">
                    {move || ndi_status_text(&ndi_status.get())}
                </div>
            </Show>

            <div class="stage-timer__display">
                <span class="stage__debug-label">"timer-display"</span>
                <div node_ref=timer_ref class="stage-timer__text">
                    {timer_text}
                </div>
            </div>
            <super::status_bar::StatusBar />
        </div>
    }
}
