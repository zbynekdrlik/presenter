use leptos::prelude::*;

use super::worship_boxes::WorshipBoxes;
use crate::state::stage::StageContext;

/// `is_api`: see [`WorshipBoxes`].
#[component]
pub fn WorshipSnv(#[prop(optional)] is_api: bool) -> impl IntoView {
    let snapshot = use_ctx!(StageContext).snapshot;
    let song = Signal::derive(move || {
        snapshot.with(|now| {
            now.as_ref()
                .and_then(|now| now.song_name.clone())
                .unwrap_or_default()
        })
    });
    let next_song = Signal::derive(move || {
        snapshot.with(|now| {
            now.as_ref()
                .and_then(|now| now.next_song_name.clone())
                .unwrap_or_default()
        })
    });
    view! {
        <div class="stage-container" data-layout="worship-snv">
            <WorshipBoxes song=song next_song=next_song is_api=is_api />
            <super::status_bar::StatusBar />
        </div>
    }
}
