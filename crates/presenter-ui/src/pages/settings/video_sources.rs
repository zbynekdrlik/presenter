//! NDI video-sources card for the settings page (#347).

use leptos::prelude::*;

use super::ToastHandle;
use crate::api::call::call;
use crate::components::modal::confirm;
use presenter_api::devices::cameras::{
    ActivateCamera, AddCamera, CameraStatus, DeactivateCameras, DeleteCamera, ListCameras,
    ReadCameras, VideoSourceState,
};
use presenter_core::{ndi_name_parts, VideoSource, VideoSourceDraft, VideoSourceId};

/// The badge text for a source state (#546).
///
/// Plain operator language, not protocol language: the person reading this is standing
/// in a church about to run a service, and the words have to tell them what to DO.
///
/// `None` means "this row has no status yet" — the first paint, or a row added
/// since the last poll. That is NOT the same as `Unknown` ("this server cannot see the
/// NDI network"), and printing the latter for the former would tell an operator with a
/// perfectly healthy server that NDI is unavailable.
pub(crate) fn status_label(state: Option<VideoSourceState>) -> &'static str {
    match state {
        None => "Zisťujem…",
        Some(VideoSourceState::Live) => "Naživo",
        Some(VideoSourceState::Failed) => "Nespustil sa",
        Some(VideoSourceState::NotBroadcasting) => "Nevysiela",
        Some(VideoSourceState::NotFound) => "Nie je v sieti",
        Some(VideoSourceState::Unreachable) => "Nedá sa pripojiť",
        Some(VideoSourceState::Ready) => "Pripravené",
        Some(VideoSourceState::Connecting) => "Pripája sa…",
        Some(VideoSourceState::Parked) => "Čaká na obrazovku",
        Some(VideoSourceState::Unknown) => "NDI nedostupné",
    }
}

/// The CSS class pair for a source state (#546).
pub(crate) fn status_class(state: Option<VideoSourceState>) -> String {
    let modifier = state.map_or("checking", VideoSourceState::as_str);
    format!("settings__status settings__status--{modifier}")
}

/// How many CONSECUTIVE status-poll failures mean the card is genuinely stale — as opposed
/// to a single blip (the page being torn down mid-fetch, a redeploy restarting the server).
///
/// A poll error must never be swallowed: stale badges the operator trusts are worse than no
/// badges. But it must not scream at the first hiccup either — an in-flight fetch aborted by
/// a page navigation is not an outage, and treating it as one filled the console (and failed
/// the zero-console-noise E2E guards) every time a page closed. So: one failure is tolerated
/// silently, two in a row and the card admits it does not know — the badges fall back to
/// "Checking…" and the failure is logged once.
pub(crate) const STALE_AFTER_FAILURES: u32 = 2;

/// Is the card's data stale after this many consecutive poll failures?
pub(crate) fn is_stale(consecutive_failures: u32) -> bool {
    consecutive_failures >= STALE_AFTER_FAILURES
}

/// The card-header badge: does this server see the NDI network at all?
///
/// `None` = the first status poll has not answered yet. It must NOT read as the failure
/// copy — that painted a red "NDI Unavailable" across a perfectly healthy server on every
/// page load, and left it there forever if the poll errored. Same lie the row badges tell
/// no more; the header was simply missed the first time round.
pub(crate) fn header_badge_label(available: Option<bool>) -> &'static str {
    match available {
        None => "Zisťujem…",
        Some(true) => "NDI dostupné",
        Some(false) => "NDI nedostupné",
    }
}

/// The header badge's class. Neutral while checking — never the red "off" modifier.
pub(crate) fn header_badge_class(available: Option<bool>) -> &'static str {
    match available {
        None => "settings__badge settings__badge--checking",
        Some(true) => "settings__badge settings__badge--ok",
        Some(false) => "settings__badge settings__badge--off",
    }
}

/// What the operator should DO about this state — shown under the row. `None` when the
/// state needs no action (live / ready / connecting).
///
/// These sentences are the entire point of #546. At PP the operator had a blank
/// stage and no idea whether to look at the server, the network, the TV, or the sending
/// machine. The answer was the sending machine — and now the page says so.
///
/// #925: `Unreachable` names the address the source is on the network at but the
/// server could not connect to (`address`) — at SNV the sender's Dante address.
pub(crate) fn status_hint(
    state: Option<VideoSourceState>,
    address: Option<&str>,
) -> Option<String> {
    match state? {
        VideoSourceState::NotFound => Some(
            "Tento názov NDI nie je v sieti. Skontroluj, či je vysielací počítač zapnutý a má \
             zapnutý výstup NDI — alebo vyber jeden z názvov nižšie."
                .to_string(),
        ),
        VideoSourceState::NotBroadcasting => Some(
            "V sieti je, ale neposiela obraz. Zapni výstup NDI na vysielacom počítači.".to_string(),
        ),
        VideoSourceState::Failed => Some(
            "Presenter nevie spustiť príjem obrazu. Chyba je v tomto serveri, nie vo vysielacom \
             počítači. Skúša to znova každých 30 sekúnd."
                .to_string(),
        ),
        VideoSourceState::Parked => Some(
            "Žiadna obrazovka ho práve nezobrazuje, preto server obraz neprijíma. Spustí sa \
             sám, keď ho niektorá obrazovka otvorí."
                .to_string(),
        ),
        VideoSourceState::Unreachable => {
            let address = address
                .map(|addr| format!(" (adresa {addr})"))
                .unwrap_or_default();
            Some(format!(
                "Zdroj je v sieti, ale nedá sa pripojiť{address}. Tento server sa k nemu \
                 nedostane — skontroluj sieť vysielacieho počítača."
            ))
        }
        _ => None,
    }
}

#[component]
pub fn VideoSourcesCard(toast: ToastHandle) -> impl IntoView {
    let sources = RwSignal::new(Vec::<VideoSource>::new());
    // `None` until the first poll answers — see `header_badge_label`.
    let ndi_available = RwSignal::new(None::<bool>);
    let discovered = RwSignal::new(Vec::<String>::new());
    let statuses = RwSignal::new(Vec::<CameraStatus>::new());
    let new_ndi_name = RwSignal::new(String::new());
    // Consecutive status-poll failures — see `STALE_AFTER_FAILURES`.
    let poll_failures = RwSignal::new(0u32);

    // #546: one call answers all three questions the operator has — can this server see
    // the NDI network, what is ON it, and is each mapped source actually working. Polled
    // on the same 5s cadence as every other live-status card on this page, because a
    // source can go silent at any moment, including mid-service.
    let poll_status = move || {
        leptos::task::spawn_local(async move {
            match call(ReadCameras, (), ()).await {
                Ok(status) => {
                    poll_failures.set(0);
                    ndi_available.set(Some(status.ndi_available));
                    discovered.set(status.discovered);
                    statuses.set(status.sources);
                }
                // Never swallow this: badges the operator trusts must not silently go stale.
                // But one failure is a blip (a page being torn down mid-fetch is not an
                // outage) — see `STALE_AFTER_FAILURES`. On the second in a row the card drops
                // back to "Checking…" and says so, once.
                Err(err) => {
                    let failures = poll_failures.get_untracked() + 1;
                    poll_failures.set(failures);
                    if is_stale(failures) {
                        if !is_stale(failures - 1) {
                            leptos::logging::warn!(
                                "video-source status poll failed {failures}x in a row — \
                                 showing the card as unknown rather than stale: {err}"
                            );
                        }
                        ndi_available.set(None);
                        discovered.set(Vec::new());
                        statuses.set(Vec::new());
                    }
                }
            }
        });
    };

    leptos::task::spawn_local(async move {
        if let Ok(list) = call(ListCameras, (), ()).await {
            sources.set(list);
        }
    });
    poll_status();

    // `forget()`, like every other poller on this page (see `settings/mod.rs`): the card
    // mounts once per page load and there is no client-side router, so the timer dies with
    // the navigation. It is NOT `on_cleanup` because gloo's `Interval` is not `Send`, and
    // leptos' `on_cleanup` requires it for the non-wasm (host) test build of this crate.
    let interval = gloo_timers::callback::Interval::new(super::STATUS_REFRESH_MS, move || {
        poll_status();
    });
    interval.forget();

    let refresh = move || {
        leptos::task::spawn_local(async move {
            if let Ok(list) = call(ListCameras, (), ()).await {
                sources.set(list);
            }
        });
        // Don't make the operator wait up to 5s to see what their click did.
        poll_status();
    };

    // The status poll already carries the discovery list, so "Scan" is just "don't make
    // me wait for the next tick" — it must not write `discovered` from a second, separate
    // endpoint that the poll would overwrite 5s later anyway.
    let scan = move |_| {
        leptos::task::spawn_local(async move {
            match call(ReadCameras, (), ()).await {
                Ok(status) => {
                    let count = status.discovered.len();
                    ndi_available.set(Some(status.ndi_available));
                    discovered.set(status.discovered);
                    statuses.set(status.sources);
                    toast.show(&format!("Nájdené zdroje NDI: {count}"), "info");
                }
                Err(err) => toast.show(&format!("Hľadanie zlyhalo: {err}"), "error"),
            }
        });
    };

    // A name that is already mapped can't be added again from this card: with the NDI name
    // as the only identity (#789), a duplicate row would be indistinguishable from the
    // original. (The API itself still accepts one — see the ticket.)
    let is_mapped = move |name: &str| sources.with(|list| list.iter().any(|s| s.ndi_name == name));
    // True while an add is in flight — until the refetched list shows the new row — so a
    // double click on a chip can't post the same name twice.
    let adding = RwSignal::new(false);

    // #789: the NDI name is the whole identity — adding a source needs nothing else.
    // Both paths (a click on a discovered name, or the typed fallback) end here.
    // `clear_input`: only the typed path owns the text box; a chip click must not wipe
    // whatever the operator is typing.
    let create_source = move |ndi_name: String, clear_input: bool| {
        if adding.get_untracked() {
            return;
        }
        // Untracked: a handler is not a reactive scope (`is_mapped` is the tracked read the
        // chips' `Memo` subscribes through).
        let already = sources.with_untracked(|list| list.iter().any(|s| s.ndi_name == ndi_name));
        if already {
            toast.show("Tento zdroj NDI už je pridaný", "error");
            return;
        }
        adding.set(true);
        leptos::task::spawn_local(async move {
            match call(AddCamera, (), VideoSourceDraft { ndi_name }).await {
                Ok(_) => {
                    if clear_input {
                        new_ndi_name.set(String::new());
                    }
                    if let Ok(list) = call(ListCameras, (), ()).await {
                        sources.set(list);
                    }
                    poll_status();
                    toast.show("Zdroj je pridaný", "success");
                }
                Err(err) => toast.show(&format!("Zdroj sa nepodarilo pridať. {err}"), "error"),
            }
            adding.set(false);
        });
    };

    let add_typed_source = move |_| {
        let ndi_name = new_ndi_name.get_untracked().trim().to_string();
        if ndi_name.is_empty() {
            toast.show("Zadaj názov NDI", "error");
            return;
        }
        create_source(ndi_name, true);
    };

    let activate = move |id: VideoSourceId| {
        leptos::task::spawn_local(async move {
            let switched = call(ActivateCamera, id, ()).await;
            // Also after an error: a source that could not start is the active one.
            refresh();
            match switched {
                Ok(_) => toast.show("Zdroj je aktívny", "success"),
                Err(err) => toast.show(&format!("Chyba: {err}"), "error"),
            }
        });
    };

    let deactivate = move |_| {
        leptos::task::spawn_local(async move {
            match call(DeactivateCameras, (), ()).await {
                Ok(()) => {
                    refresh();
                    toast.show("Zdroje sú vypnuté", "success");
                }
                Err(err) => toast.show(&format!("Chyba: {err}"), "error"),
            }
        });
    };

    let delete_source = move |id: VideoSourceId| {
        if !confirm("Odstrániť tento zdroj videa?") {
            return;
        }
        leptos::task::spawn_local(async move {
            match call(DeleteCamera, id, ()).await {
                Ok(()) => {
                    refresh();
                    toast.show("Zdroj je odstránený", "success");
                }
                Err(err) => toast.show(&format!("Chyba: {err}"), "error"),
            }
        });
    };

    view! {
        <section class="settings__card" data-role="video-sources-card">
            <header class="settings__card-header">
                <div>
                    <h2>"Zdroje videa"</h2>
                    <p>"Zdroje NDI pre pódiové obrazovky"</p>
                </div>
                <div class="settings__badge-group">
                    <span class=move || header_badge_class(ndi_available.get())
                        data-role="ndi-header-badge">
                        {move || header_badge_label(ndi_available.get())}
                    </span>
                </div>
            </header>
            <div class="settings__source-list" data-role="video-source-list">
                <For
                    each=move || sources.get()
                    // Keyed on identity, NOT on the live state: the badge, hint and detail
                    // below read `statuses` through reactive closures, so they update on
                    // every poll without destroying and rebuilding the row (and its buttons).
                    key=|s: &VideoSource| s.id
                    children=move |source: VideoSource| {
                        let id = source.id;
                        let listed_active = source.is_active;

                        // This row's live status, re-read on every poll. A `Memo` (not a plain
                        // closure) because it is `Copy`, so the badge, the class, the hint and
                        // the detail can each hold it. An id with no entry yet has no state:
                        // "Checking…", never "NDI unavailable".
                        let status = Memo::new(move |_| {
                            statuses.with(|list| list.iter().find(|st| st.id == id).cloned())
                        });
                        let state = move || status.with(|st| st.as_ref().map(|st| st.state));
                        let detail = move || status.get().and_then(|st| st.detail);
                        let unreachable_at =
                            move || status.get().and_then(|st| st.unreachable_address);
                        // The DOT and the BUTTON come from the POLLED status, not from the
                        // `sources` list — that list is only refetched by this tab's own
                        // actions, so activating from a second tab (or Companion) used to leave
                        // this row's badge saying "Live" next to a grey dot and an "Activate"
                        // button, forever, until a manual reload. Fall back to the listed value
                        // only until the first poll lands.
                        let is_active = move || {
                            status.get().map(|st| st.is_active).unwrap_or(listed_active)
                        };
                        let dot_class = move || if is_active() {
                            "settings__source-dot settings__source-dot--active"
                        } else {
                            "settings__source-dot"
                        };
                        view! {
                            <div class="settings__source-item" data-role="video-source-row"
                                data-source-id=id.to_string()>
                                <div class=dot_class></div>
                                <div class="settings__source-info">
                                    <NdiNameParts ndi_name=source.ndi_name.clone() chip=false />
                                    {move || status_hint(state(), unreachable_at().as_deref()).map(|text| view! {
                                        <div class="settings__source-hint"
                                            data-role="video-source-hint"
                                            data-source-id=id.to_string()>{text}</div>
                                    })}
                                    // The pipeline's own error text, when it has one — the most
                                    // specific "why" the server can give.
                                    {move || detail().map(|text| view! {
                                        <div class="settings__source-detail"
                                            data-role="video-source-detail">{text}</div>
                                    })}
                                </div>
                                <span class=move || status_class(state())
                                    data-role="video-source-status"
                                    data-source-id=id.to_string()
                                    data-state=move || state().map(VideoSourceState::as_str).unwrap_or_default()>
                                    {move || status_label(state())}
                                </span>
                                // #875 H4: ONE label, the state is the look (the shared
                                // `ui-toggle`, H3's Ableton pattern): on = this source is
                                // the one on the stage displays, a click switches it off;
                                // off = a click makes it the active one.
                                <button type="button" class="ui-toggle"
                                    data-role="video-source-active"
                                    data-state=move || if is_active() { "on" } else { "off" }
                                    aria-pressed=move || is_active().to_string()
                                    title=move || if is_active() {
                                        "Aktívny zdroj — kliknutím ho vypneš"
                                    } else {
                                        "Kliknutím z neho urobíš aktívny zdroj"
                                    }
                                    on:click=move |_| {
                                        let active_now = status
                                            .get_untracked()
                                            .map(|st| st.is_active)
                                            .unwrap_or(listed_active);
                                        if active_now {
                                            deactivate(());
                                        } else {
                                            activate(id);
                                        }
                                    }>"Aktívny"</button>
                                <button class="ui-button ui-button--danger" data-role="video-source-delete"
                                    on:click=move |_| delete_source(id)>"Odstrániť"</button>
                            </div>
                        }
                    }
                />
            </div>
            // What is ACTUALLY on the network, right next to what is mapped. This one line
            // is what turns "RESOLUME-PP (cg-obs) vs STREAM-PP (stream)" from a two-hour
            // investigation into something the operator spots at a glance (#546). #789: each
            // name is also the way to ADD it — one click, nothing typed.
            <Show when=move || ndi_available.get() == Some(true)>
                <div class="settings__discovered" data-role="ndi-discovered">
                    <span class="settings__discovered-title">"Teraz v sieti: "</span>
                    <Show
                        when=move || !discovered.get().is_empty()
                        fallback=|| view! {
                            <span class="settings__discovered-empty">
                                "nič — žiadny zdroj NDI nevysiela."
                            </span>
                        }
                    >
                        <For
                            each=move || discovered.get()
                            key=|name: &String| name.clone()
                            children=move |name: String| {
                                // A `Memo` (Copy) so both the disabled state and the tooltip
                                // can read it; it follows `sources`, so a chip greys out the
                                // moment its source is added (from here or anywhere else).
                                let mapped_name = name.clone();
                                let mapped = Memo::new(move |_| is_mapped(&mapped_name));
                                let add_name = name.clone();
                                let chip_name = name.clone();
                                let title = move || if mapped.get() {
                                    "Už je pridaný"
                                } else {
                                    "Pridať tento zdroj"
                                };
                                view! {
                                    <button type="button" class="settings__discovered-name"
                                        data-role="ndi-discovered-name"
                                        data-ndi-name=chip_name
                                        prop:disabled=move || mapped.get() || adding.get()
                                        title=title
                                        on:click=move |_| create_source(add_name.clone(), false)>
                                        <NdiNameParts ndi_name=name chip=true />
                                    </button>
                                }
                            }
                        />
                    </Show>
                </div>
            </Show>
            <div class="settings__form" data-role="add-video-source-form">
                <div class="settings__form-header">
                    <h3>"Pridať zdroj videa"</h3>
                </div>
                <p class="settings__form-hint">
                    "Klikni na zdroj v riadku „Teraz v sieti“ alebo napíš jeho názov NDI."
                </p>
                <div class="settings__ndi-field">
                    <label>"Zdroj NDI"</label>
                    <div class="settings__ndi-select">
                        <input type="text" placeholder="CAM1 (usb)" class="settings__input"
                            data-role="video-source-ndi-name" list="ndi-sources"
                            aria-required="true"
                            prop:value=move || new_ndi_name.get()
                            on:input=move |ev| new_ndi_name.set(event_target_value(&ev)) />
                        <datalist id="ndi-sources">
                            <For
                                each=move || discovered.get()
                                key=|s: &String| s.clone()
                                children=|name: String| view! { <option value=name.clone()></option> }
                            />
                        </datalist>
                        <button class="ui-button" data-role="video-source-scan" on:click=scan>"Hľadať"</button>
                    </div>
                </div>
                <button class="ui-button ui-button--primary settings__add-source" data-role="video-source-add"
                    on:click=add_typed_source>"+ Pridať zdroj"</button>
            </div>
        </section>
    }
}

/// One NDI name shown as its two parts (#789): the SOURCE in bold, the sending PC under
/// it. A name without the `MACHINE (Source)` shape is shown whole, with no PC line.
///
/// `chip` picks the data-roles: a mapped row's parts are `video-source-name` /
/// `video-source-machine`, a discovered chip's are `ndi-discovered-source` /
/// `ndi-discovered-machine` — so a row locator never matches a chip.
#[component]
fn NdiNameParts(ndi_name: String, chip: bool) -> impl IntoView {
    let (machine, source) = ndi_name_parts(&ndi_name);
    let machine = machine.map(str::to_string);
    let source = source.to_string();
    let (source_role, machine_role) = if chip {
        ("ndi-discovered-source", "ndi-discovered-machine")
    } else {
        ("video-source-name", "video-source-machine")
    };
    view! {
        <span class="settings__ndi-parts">
            <strong class="settings__source-label" data-role=source_role>{source}</strong>
            {machine.map(|pc| view! {
                <span class="settings__source-ndi" data-role=machine_role>{pc}</span>
            })}
        </span>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use VideoSourceState::{
        Connecting, Failed, Live, NotBroadcasting, NotFound, Parked, Ready, Unknown, Unreachable,
    };

    /// The words the operator reads. The PP outage was not caused by a missing feature —
    /// it was caused by the UI saying NOTHING while the server knew the answer. So the
    /// copy is the deliverable, and it is pinned.
    #[test]
    fn every_state_has_plain_operator_copy() {
        assert_eq!(status_label(Some(Live)), "Naživo");
        assert_eq!(status_label(Some(NotBroadcasting)), "Nevysiela");
        assert_eq!(status_label(Some(NotFound)), "Nie je v sieti");
        assert_eq!(status_label(Some(Ready)), "Pripravené");
        assert_eq!(status_label(Some(Connecting)), "Pripája sa…");
        assert_eq!(status_label(Some(Unknown)), "NDI nedostupné");
        assert_eq!(status_label(Some(Unreachable)), "Nedá sa pripojiť");
        assert_eq!(status_label(Some(Parked)), "Čaká na obrazovku");
        assert_eq!(status_label(Some(Failed)), "Nespustil sa");
    }

    /// The fault is in this server, so nobody is sent to the sending machine.
    #[test]
    fn a_source_that_did_not_start_points_at_this_server() {
        let hint = status_hint(Some(Failed), None).expect("it says what is wrong");
        assert!(hint.contains("Chyba je v tomto serveri"), "{hint}");
        assert_eq!(
            status_class(Some(Failed)),
            "settings__status settings__status--failed"
        );
    }

    /// #979: a parked source is fine — it says why no video is pulled and that it
    /// starts on its own, in the neutral colour (never the amber "sending nothing").
    #[test]
    fn a_parked_source_explains_itself_in_the_neutral_colour() {
        assert_eq!(
            status_class(Some(Parked)),
            "settings__status settings__status--parked"
        );
        let hint = status_hint(Some(Parked), None).expect("parked must explain itself");
        assert!(hint.contains("Žiadna obrazovka"), "{hint}");
        assert!(hint.contains("Spustí sa"), "{hint}");
    }

    /// A row whose status has not arrived yet (first paint, or a source added since the
    /// last poll) is NOT a server without NDI. Printing "NDI unavailable" there tells an
    /// operator with a perfectly healthy server to go hunt a phantom fault.
    #[test]
    fn a_not_yet_loaded_status_reads_checking_not_ndi_unavailable() {
        assert_eq!(status_label(None), "Zisťujem…");
        assert_eq!(
            status_class(None),
            "settings__status settings__status--checking"
        );
    }

    /// A single failed poll is a blip — a page torn down mid-fetch, a server restarting
    /// during a deploy. Two in a row means the card genuinely does not know any more.
    #[test]
    fn one_failed_poll_is_a_blip_two_in_a_row_is_stale() {
        assert!(!is_stale(0));
        assert!(
            !is_stale(1),
            "a single failure must not blank the card or shout"
        );
        assert!(is_stale(2));
        assert!(is_stale(7));
    }

    /// The card HEADER badge told the same lie the row badges no longer tell: it is painted
    /// from a plain `bool` initialised to `false`, so every load of a perfectly healthy
    /// server flashed "NDI Unavailable" (and hid the "on the network now" list) until the
    /// first poll landed — and stayed there forever if that poll errored.
    #[test]
    fn the_header_badge_says_checking_until_the_first_poll_answers() {
        assert_eq!(header_badge_label(None), "Zisťujem…");
        assert_eq!(header_badge_label(Some(true)), "NDI dostupné");
        assert_eq!(header_badge_label(Some(false)), "NDI nedostupné");
    }

    /// …and it must not wear the RED "off" class while it is merely waiting.
    #[test]
    fn the_header_badge_is_not_red_while_it_is_still_checking() {
        assert_eq!(
            header_badge_class(None),
            "settings__badge settings__badge--checking"
        );
        assert_eq!(
            header_badge_class(Some(true)),
            "settings__badge settings__badge--ok"
        );
        assert_eq!(
            header_badge_class(Some(false)),
            "settings__badge settings__badge--off"
        );
    }

    /// #925: the SNV case names the address the server cannot reach, so the operator
    /// (and whoever they call) knows WHICH network is wrong; red like `not-found`.
    #[test]
    fn unreachable_names_the_address_it_cannot_reach() {
        let hint = status_hint(Some(Unreachable), Some("10.77.7.107:5961"))
            .expect("unreachable must explain itself");
        assert!(
            hint.starts_with("Zdroj je v sieti, ale nedá sa pripojiť (adresa 10.77.7.107:5961)."),
            "{hint}"
        );
        let no_address = status_hint(Some(Unreachable), None).expect("still explains itself");
        assert!(
            no_address.starts_with("Zdroj je v sieti, ale nedá sa pripojiť. "),
            "no empty parentheses without an address: {no_address}"
        );
        assert_eq!(
            status_class(Some(Unreachable)),
            "settings__status settings__status--unreachable"
        );
    }

    #[test]
    fn class_is_built_from_the_state() {
        assert_eq!(
            status_class(Some(NotFound)),
            "settings__status settings__status--not-found"
        );
        assert_eq!(
            status_class(Some(Live)),
            "settings__status settings__status--live"
        );
    }

    /// Only the BROKEN states get a hint — a hint under a working source is noise.
    #[test]
    fn only_the_broken_states_tell_the_operator_what_to_do() {
        let not_found = status_hint(Some(NotFound), None).expect("not-found must explain itself");
        assert!(
            not_found.contains("nie je v sieti"),
            "the hint must name the actual problem: {not_found}"
        );

        let silent =
            status_hint(Some(NotBroadcasting), None).expect("not-broadcasting must explain itself");
        assert!(
            silent.contains("vysielacom počítači"),
            "the hint must point at the sending machine: {silent}"
        );

        assert_eq!(status_hint(Some(Live), None), None);
        assert_eq!(
            status_hint(Some(Live), Some("10.77.9.201:5961")),
            None,
            "a working source never gets a hint, address or not"
        );
        assert_eq!(status_hint(Some(Ready), None), None);
        assert_eq!(status_hint(Some(Connecting), None), None);
        assert_eq!(status_hint(Some(Unknown), None), None);
    }
}
