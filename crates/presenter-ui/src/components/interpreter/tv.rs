//! `?layout=tv` (#852 spec §8.3): the stage TV read from 2–3 m. No controls,
//! no scroll: the newest 2 tips younger than 5 min in a strip on top, the
//! last 2 closed sentences + the open one in big type, the Bible area on the
//! right: the newest places the guest named (#1042; never the wall). Same
//! models and sockets as the tablet.

use super::places::run_clock;
use crate::components::interpreter::{PlacesModel, TipsModel, TranscriptModel, TvPlaces};
use crate::state::interpreter::{tip_meta, tip_pair};
use crate::state::interpreter_view::{tv_tips, TV_SENTENCES};
use crate::ws::listen::use_listen_websocket;
use leptos::prelude::*;
use std::rc::Rc;

#[component]
pub fn TvLayout(tips: TipsModel, places: PlacesModel) -> impl IntoView {
    let transcript = TranscriptModel::new();
    let _listen_ws = use_listen_websocket(Rc::new(move |message| transcript.apply(message)));
    let newest = transcript.newest(TV_SENTENCES);
    let now_ms = RwSignal::new(js_sys::Date::now());
    run_clock(now_ms);
    let active = tips.active();
    let shown_tips = Memo::new(move |_| active.with(|list| tv_tips(list, now_ms.get())));
    view! {
        <main class="interpreter-tv" data-role="interpreter-tv">
            <ul class="interpreter-tv__tips" data-role="interpreter-tv-tips">
                <For each=move || shown_tips.get() key=|tip| tip.id let:tip>
                    <li class="interpreter-tv__tip" data-role="interpreter-tv-tip">
                        <span class="interpreter-tv__tip-label">"TIP"</span>
                        <span class="interpreter-tv__tip-text">
                            {tip_pair(&tip).or_else(|| tip.note.clone()).unwrap_or_default()}
                        </span>
                        <span class="interpreter-tv__tip-meta">{tip_meta(&tip, &chrono::Local)}</span>
                    </li>
                </For>
            </ul>
            <section class="interpreter-tv__transcript" data-role="interpreter-tv-transcript">
                <For each=move || newest.get().0 key=|sentence| sentence.id let:sentence>
                    <p class="interpreter-tv__sentence" data-role="interpreter-tv-sentence">{sentence.text}</p>
                </For>
                <Show when=move || newest.with(|(_, tail)| tail.is_some())>
                    <p class="interpreter-tv__sentence interpreter-tv__tail">
                        {move || newest.with(|(_, tail)| tail.as_ref().map(|t| t.final_text.clone()).unwrap_or_default())}
                        <span class="interpreter-tv__partial">
                            {move || newest.with(|(_, tail)| tail.as_ref().map(|t| t.partial_text.clone()).unwrap_or_default())}
                        </span>
                    </p>
                </Show>
            </section>
            <aside class="interpreter-tv__side">
                <TvPlaces model=places />
            </aside>
        </main>
    }
}
