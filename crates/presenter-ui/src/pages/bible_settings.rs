//! Nastavenie of Biblia: how long a slide may be, and which translations have a
//! key of their own (`bible_preferred.rs`).

use leptos::prelude::*;
use presenter_api::bible::console::{ReadPreferences, SavePreferences};
use presenter_api::bible::prepared::{ListAsk, ListPrepared, RepackAsk, RepackPrepared};
use presenter_core::bible::CHARACTER_LIMIT_RANGE;

use super::bible_preferred::PreferredTranslations;
use super::bible_prepared_list::reload_presentation_lists;
use crate::api::call::call;
use crate::components::icon::{icon, MINUS, PLUS};
use crate::state::app_context::AppContext;
use crate::state::bible::BibleState;

/// What − and + change the limit by.
const STEP: i64 = 10;

fn within_range(limit: i64) -> u32 {
    let (least, most) = (*CHARACTER_LIMIT_RANGE.start(), *CHARACTER_LIMIT_RANGE.end());
    limit.clamp(i64::from(least), i64::from(most)) as u32
}

#[component]
pub(super) fn BibleSettings() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let limit = bs.character_limit;
    // #1039: the re-pack offered after a save that changed the limit — the
    // SAVED limit and how many presentations it covers.
    let repack_offer: RwSignal<Option<RepackOffer>> = RwSignal::new(None);
    // Finished saves, the settle marker the E2E waits for (`data-saves`).
    let saves_done = RwSignal::new(0u32);

    let on_typed = move |ev: web_sys::Event| {
        if let Ok(typed) = event_target_value(&ev).parse::<i64>() {
            limit.set(Some(within_range(typed)));
        }
    };
    let step = move |by: i64| {
        limit.update(|limit| *limit = limit.map(|now| within_range(i64::from(now) + by)));
    };
    let is_unknown = move || limit.with(Option::is_none);
    let on_save = move |_| {
        let Some(limit) = limit.get_untracked() else {
            return;
        };
        let draft = presenter_core::BiblePreferencesDraft {
            main_translation: bs.selected_translation.get_untracked(),
            secondary_translation: bs.secondary_translation.get_untracked(),
            character_limit: Some(limit),
            ..Default::default()
        };
        leptos::task::spawn_local(async move {
            // #1039: the limit stored before this save, to offer the re-pack
            // only when the save changed it.
            let previous = call(ReadPreferences, (), ()).await.ok();
            let previous = previous.map(|preferences| preferences.character_limit);
            match call(SavePreferences, (), draft).await {
                Ok(()) => {
                    ctx.talk.good("Nastavenie uložené");
                    if previous != Some(limit) {
                        offer_repack(repack_offer, limit).await;
                    }
                }
                Err(err) => ctx.talk.failed("Uloženie zlyhalo", &err),
            }
            let _ = saves_done.try_update(|n| *n += 1);
        });
    };
    view! {
        <header class="list-head">
            <h2>"Slajdy"</h2>
        </header>
        <div class="verse-limit" data-saves=move || saves_done.get().to_string()>
            <label for="char-limit">"Najviac znakov na slajde"</label>
            <span>
                <button
                    type="button"
                    class="ws-button ws-icon"
                    data-role="char-limit-less"
                    aria-label="Menej znakov"
                    prop:disabled=is_unknown
                    on:click=move |_| step(-STEP)
                >
                    {icon(MINUS)}
                </button>
                <input
                    type="number"
                    id="char-limit"
                    data-role="char-limit"
                    inputmode="numeric"
                    min=CHARACTER_LIMIT_RANGE.start().to_string()
                    max=CHARACTER_LIMIT_RANGE.end().to_string()
                    prop:disabled=is_unknown
                    prop:value=move || limit.get().map(|limit| limit.to_string()).unwrap_or_default()
                    on:change=on_typed
                />
                <button
                    type="button"
                    class="ws-button ws-icon"
                    data-role="char-limit-more"
                    aria-label="Viac znakov"
                    prop:disabled=is_unknown
                    on:click=move |_| step(STEP)
                >
                    {icon(PLUS)}
                </button>
            </span>
            <button
                type="button"
                class="ws-button"
                data-role="save-preferences"
                prop:disabled=is_unknown
                on:click=on_save
            >
                "Uložiť limit"
            </button>
            <RepackKey offer=repack_offer />
        </div>
        <PreferredTranslations />
    }
}

/// #1039: the re-pack the button offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RepackOffer {
    /// The limit that was SAVED (the field may hold an unsaved one since).
    limit: u32,
    /// Active presentations that are not sermons.
    count: usize,
}

/// #1039: count the presentations a re-pack covers (active, not sermons) and
/// offer the button for the saved `limit` when there is any.
async fn offer_repack(offer: RwSignal<Option<RepackOffer>>, limit: u32) {
    let count = call(ListPrepared, (), ListAsk::default())
        .await
        .map(|list| list.iter().filter(|p| p.sermon_date.is_none()).count())
        .unwrap_or(0);
    let _ = offer.try_set((count > 0).then_some(RepackOffer { limit, count }));
}

/// #1039: "Použiť aj na prezentácie (N)" — re-packs the saved presentations to
/// the new character limit; shown only after a save that changed the limit,
/// never automatic.
#[component]
fn RepackKey(offer: RwSignal<Option<RepackOffer>>) -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let busy = RwSignal::new(false);
    let on_click = move |_| {
        let Some(RepackOffer { limit, .. }) = offer.get_untracked() else {
            return;
        };
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        leptos::task::spawn_local(async move {
            let ask = RepackAsk {
                character_limit: Some(limit),
            };
            match call(RepackPrepared, (), ask).await {
                Ok(report) => {
                    let all = &report.presentations;
                    let changed = all.iter().filter(|p| p.changed).count();
                    let said = format!(
                        "Prezentácie upravené na limit {}: zmenené {changed} z {}",
                        report.character_limit,
                        all.len()
                    );
                    ctx.talk.good(said);
                    let _ = offer.try_set(None);
                    reload_presentation_lists(bs).await;
                }
                Err(err) => ctx.talk.failed("Úprava prezentácií zlyhala", &err),
            }
            let _ = busy.try_set(false);
        });
    };
    let count = move || offer.get().map_or(0, |offer| offer.count);
    view! {
        <Show when=move || offer.get().is_some()>
            <button
                type="button"
                class="ws-button"
                data-role="repack-presentations"
                title="Prerozdelí verše uložených prezentácií podľa uloženého limitu znakov (archív a kázne sa nemenia)"
                prop:disabled=move || busy.get()
                on:click=on_click
            >
                {move || format!("Použiť aj na prezentácie ({})", count())}
            </button>
        </Show>
    }
}
