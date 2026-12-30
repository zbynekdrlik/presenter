use leptos::html::Div;
use leptos::prelude::*;
use presenter_core::format_elapsed;

use crate::state::stage::StageContext;
use crate::utils::autofit::autofit_effect;
use crate::utils::sermon_clock::LimitZone;

const MAX_FONT: f64 = 300.0;

#[component]
pub fn PreachLayout() -> impl IntoView {
    let on_now = use_ctx!(StageContext).on_now;
    let sermon = move || on_now.timers_overview().map(|timers| timers.preach_timer);
    let time = move || format_elapsed(sermon().map_or(0, |sermon| sermon.seconds_elapsed));
    let is_over = move || sermon().is_some_and(|sermon| LimitZone::of(&sermon) == LimitZone::Over);
    let element = NodeRef::<Div>::new();
    autofit_effect(element, MAX_FONT, time);
    view! {
        <div class="stage-container" data-layout="preach">
            <div class="stage-preach__display">
                <span class="stage__debug-label">"preach-display"</span>
                <div
                    node_ref=element
                    class="stage-preach__text"
                    class:stage-preach__text--overtime=is_over
                >
                    {time}
                </div>
            </div>
            <super::status_bar::StatusBar />
        </div>
    }
}
