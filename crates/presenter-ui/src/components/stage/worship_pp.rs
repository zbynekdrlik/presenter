use leptos::prelude::*;

use super::worship_boxes::WorshipBoxes;
use super::worship_pp_helpers::{
    active_sidebar_index, current_song_from_entries, next_song_from_entries,
    scroll_active_entry_into_view,
};
use crate::state::stage::StageContext;
use crate::utils::text::clean_song_name;

#[component]
pub fn WorshipPp() -> impl IntoView {
    let ctx = use_ctx!(StageContext);

    let playlist_entries = move || {
        ctx.snapshot
            .get()
            .and_then(|s| s.playlist_entries)
            .unwrap_or_default()
    };

    // #496: the sidebar <For> keys by the unique row INDEX (a repeated song
    // shares name + presentation_id, which collided under the old name key).
    // Iterate plain indices — the row reads its name/active-state reactively
    // from the snapshot by index, so the entries themselves aren't carried. The
    // `view!` macro needs `each` as a named closure, not an inline `move ||`.
    let entry_indices = move || (0..playlist_entries().len()).collect::<Vec<usize>>();

    // Both names are the playlist's: what Presenter plays, not what AbleSet says
    // (#461). There is no next song after the last one, nor without a song now.
    let song = Signal::derive(move || current_song_from_entries(&playlist_entries()));
    let next_song = Signal::derive(move || next_song_from_entries(&playlist_entries()));

    // Auto-scroll the playlist sidebar so the ACTIVE song stays visible as the
    // service advances past the ~10 rows that fit at 1080p (#461). Tracks the
    // active entry's INDEX (#496: the explicit triggered occurrence from the
    // snapshot, not the first name/id match) so the scroll fires on each advance
    // AND targets the correct row when a set repeats a song. When the active
    // index changes, defers one tick (Timeout 0) so the `--active` class is
    // applied to the DOM before scrolling, then centers the active row.
    {
        let snapshot = ctx.snapshot;
        Effect::new(move |prev: Option<Option<usize>>| {
            let active_idx = snapshot.with(|opt| {
                opt.as_ref().and_then(|s| {
                    s.playlist_entries
                        .as_ref()
                        .and_then(|entries| active_sidebar_index(entries, s.active_entry_index))
                })
            });
            if active_idx.is_some() && active_idx != prev.flatten() {
                gloo_timers::callback::Timeout::new(0, scroll_active_entry_into_view).forget();
            }
            active_idx
        });
    }

    view! {
        <div class="stage-container" data-layout="worship-pp">
            <div class="stage-pp__slides-area">
                <WorshipBoxes song=song next_song=next_song />
            </div>

            <div class="stage-pp__playlist-sidebar">
                <span class="stage__debug-label">"playlist-sidebar"</span>
                <For
                    each=entry_indices
                    key=|idx| *idx
                    children=move |idx| {
                        // #496: key by INDEX (unique) — a repeated song shares
                        // name AND presentation_id, so name-keying collided and
                        // highlighted/scrolled the wrong occurrence. Both the
                        // active-class AND the display name are read REACTIVELY
                        // from the snapshot by index, so the highlight follows
                        // the triggered occurrence and the name stays correct
                        // even if the playlist is edited live.
                        let snapshot = ctx.snapshot;
                        let is_active = move || {
                            snapshot.with(|opt| {
                                opt.as_ref()
                                    .and_then(|s| {
                                        s.playlist_entries.as_ref().map(|entries| {
                                            active_sidebar_index(entries, s.active_entry_index)
                                                == Some(idx)
                                        })
                                    })
                                    .unwrap_or(false)
                            })
                        };
                        let class = move || {
                            if is_active() {
                                "stage-pp__playlist-entry stage-pp__playlist-entry--active"
                            } else {
                                "stage-pp__playlist-entry"
                            }
                        };
                        let display_name = move || {
                            snapshot.with(|opt| {
                                opt.as_ref()
                                    .and_then(|s| s.playlist_entries.as_ref())
                                    .and_then(|entries| entries.get(idx))
                                    .map(|e| clean_song_name(&e.name))
                                    .unwrap_or_default()
                            })
                        };
                        view! { <div class=class>{display_name}</div> }
                    }
                />
            </div>

            <super::status_bar::StatusBar />
        </div>
    }
}
