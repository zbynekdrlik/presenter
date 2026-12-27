//! Settings → "Počúvanie" (#852 C1b, spec §5.6): what the four microphones hear
//! (`listen_mics.rs`), the recorder's per-day switch and the transcription
//! (`listen_transcription.rs`). Everything shown comes from ONE poll of
//! `GET /listen/status`, every 2 s while the card is on screen (C1b-7). There is
//! no microphone to set up: which source feeds a channel is Dante patching. All
//! copy is Slovak.

use leptos::prelude::*;
use presenter_api::listening::{ReadListening, SwitchRecorder};
use presenter_core::listen::recorder::{RecorderStatus, RecorderToggle, RECORDING_RETENTION_DAYS};
use presenter_core::listen::status::ListenStatus;

use super::list_card::failure_text;
use super::list_sync::ResponseOrder;
use super::listen_mics::Mics;
use super::listen_transcription::Transcription;
use super::video_sources::is_stale;
use super::ToastHandle;
use crate::api::call::call;

/// The health poll: fast enough to watch a level move; a quiet GET (#850 O1).
const LISTEN_STATUS_REFRESH_MS: u32 = 2_000;
/// The line under the recorder switch.
fn recorder_line(recorder: &RecorderStatus) -> String {
    match (recorder.enabled, recorder.enabled_for) {
        (true, Some(day)) => format!(
            "Nahráva sa do {}/{} — vypne sa samo o polnoci. \
             Nahrávky sa mažú po {RECORDING_RETENTION_DAYS} dňoch.",
            recorder.root,
            day.format("%Y-%m-%d")
        ),
        _ if recorder.mics.is_empty() => {
            "Nahrávanie je vypnuté. Tento počítač nemá žiadne mikrofóny.".to_string()
        }
        _ => format!(
            "Nahrávanie je vypnuté. Zapína sa vždy len na dnešný deň; \
             nahrávky sa mažú po {RECORDING_RETENTION_DAYS} dňoch."
        ),
    }
}

/// The line under the switch: the recorder's own, or that its state is unknown
/// (no status yet, or the polls failed).
fn recorder_state_line(recorder: Option<&RecorderStatus>) -> String {
    recorder.map_or_else(
        || "Stav nahrávania nie je známy.".to_string(),
        recorder_line,
    )
}

/// What the card shows after a status poll whose answer is `fresh`: the fresh
/// status; the last one after a single failure (a blip — a page torn down
/// mid-fetch); nothing after two in a row, so the badges read "—" rather than
/// stale numbers (`video_sources::is_stale`). Also the failures in a row.
fn after_poll(
    shown: Option<ListenStatus>,
    failures: u32,
    fresh: Option<ListenStatus>,
) -> (Option<ListenStatus>, u32) {
    match fresh {
        Some(fresh) => (Some(fresh), 0),
        None => {
            let failures = failures.saturating_add(1);
            (if is_stale(failures) { None } else { shown }, failures)
        }
    }
}

/// What one tick of the poll does.
#[derive(Debug, PartialEq, Eq)]
enum Tick {
    /// The card is on screen: fetch the status.
    Fetch,
    /// The card is hidden and still holds a status: drop it.
    Forget,
    /// The card is hidden and holds nothing.
    Idle,
}

/// The operator keeps the Settings panel mounted under `display: none`: a hidden
/// card fetches nothing and forgets its last status, so an hours-old "prijíma" or
/// a checked switch never greets whoever opens Settings (the badges read "—"
/// until the first visible tick).
fn tick(visible: bool, holds_status: bool) -> Tick {
    match (visible, holds_status) {
        (true, _) => Tick::Fetch,
        (false, true) => Tick::Forget,
        (false, false) => Tick::Idle,
    }
}

/// Ask what is heard now and every 2 s while `section` is on screen (see
/// [`tick`]); returns the fetch for an immediate refresh. Numbered: an older
/// answer never replaces a newer one, nor, once the card was hidden, one that
/// was still in flight.
fn start_status_poll(
    status: RwSignal<Option<ListenStatus>>,
    section: NodeRef<leptos::html::Section>,
) -> impl Fn() + Copy + 'static {
    let order = ResponseOrder::default();
    let failures = StoredValue::new(0u32);
    let fetch = move || {
        leptos::task::spawn_local(async move {
            let seq = order.begin();
            let answer = call(ReadListening, (), ()).await;
            if !order.accept(seq) {
                return;
            }
            let fresh = answer.as_ref().ok().cloned();
            let (shown, count) = after_poll(status.get_untracked(), failures.get_value(), fresh);
            if let Err(err) = &answer {
                if is_stale(count) && !is_stale(count - 1) {
                    leptos::logging::warn!(
                        "listen status poll failed {count}x in a row — showing it as unknown: {err}"
                    );
                }
            }
            failures.set_value(count);
            status.set(shown);
        });
    };
    fetch();
    gloo_timers::callback::Interval::new(LISTEN_STATUS_REFRESH_MS, move || {
        let visible = section
            .get_untracked()
            .is_some_and(|el| el.offset_parent().is_some());
        match tick(visible, status.with_untracked(Option::is_some)) {
            Tick::Fetch => fetch(),
            Tick::Forget => {
                // numbering a request nobody sends drops any answer still in flight
                let seq = order.begin();
                order.accept(seq);
                failures.set_value(0);
                status.set(None);
            }
            Tick::Idle => {}
        }
    })
    .forget();
    fetch
}

/// The switch's box shows `checked`.
fn set_switch(switch_ref: NodeRef<leptos::html::Input>, checked: bool) {
    if let Some(el) = switch_ref.get_untracked() {
        el.set_checked(checked);
    }
}

/// The recorder switch: a toast and a fresh status. Once it is answered the box shows what the server stored; when it fails, the state
/// from before the click.
fn recorder_switch<R>(
    toast: ToastHandle,
    switching: RwSignal<bool>,
    switch_ref: NodeRef<leptos::html::Input>,
    refresh: R,
) -> impl Fn(leptos::ev::Event) + 'static
where
    R: Fn() + Copy + 'static,
{
    move |ev| {
        let enabled = event_target_checked(&ev);
        switching.set(true);
        leptos::task::spawn_local(async move {
            match call(SwitchRecorder, (), RecorderToggle { enabled }).await {
                Ok(setting) => {
                    set_switch(switch_ref, setting.enabled_for.is_some());
                    toast.show(
                        if enabled {
                            "Nahrávanie je zapnuté na dnešný deň."
                        } else {
                            "Nahrávanie je vypnuté."
                        },
                        "success",
                    );
                }
                Err(err) => {
                    set_switch(switch_ref, !enabled);
                    let message = failure_text("Nahrávanie sa nepodarilo prepnúť.", &err);
                    toast.show(&message, "error");
                }
            }
            switching.set(false);
            refresh();
        });
    }
}

/// The Počúvanie card.
#[component]
pub fn ListenCard(toast: ToastHandle) -> impl IntoView {
    let status = RwSignal::new(None::<ListenStatus>);
    let section = NodeRef::<leptos::html::Section>::new();
    let refresh = start_status_poll(status, section);
    let recorder = Memo::new(move |_| status.with(|s| s.as_ref().map(|s| s.recorder.clone())));
    let recording_on = Memo::new(move |_| recorder.with(|r| r.as_ref().is_some_and(|r| r.enabled)));
    // no status: the box is neither on nor off (indeterminate, never "not recording")
    let unknown = Memo::new(move |_| recorder.with(Option::is_none));
    // no switch without a status, nor ON on a box without mics (it stays switchable OFF)
    let locked = Memo::new(move |_| {
        recorder.with(|r| r.as_ref().is_none_or(|r| !r.enabled && r.mics.is_empty()))
    });
    let switching = RwSignal::new(false);
    let switch_ref = NodeRef::<leptos::html::Input>::new();
    let on_switch = recorder_switch(toast, switching, switch_ref, refresh);
    let mics = move || status.with(|s| s.as_ref().map(|s| s.mics.len().to_string()));

    view! {
        <section class="settings__card" data-role="listen-card" node_ref=section>
            <header class="settings__card-header">
                <div>
                    <h2>"Počúvanie"</h2>
                    <p>"Mikrofóny, ktoré Presenter počúva pre prepis, preklad hosťom a nahrávky: štyri pevné kanály Dante „mic 1“ až „mic 4“. Čo do nich ide, sa zapája v Dante."</p>
                </div>
                <div class="settings__badge-group">
                    <span class="settings__badge" data-role="listen-count">
                        {move || mics().unwrap_or_else(|| "—".to_string())}
                    </span>
                    <span class="settings__badge-label">"mikrofóny"</span>
                </div>
            </header>
            <Mics status=status />
            <div class="settings__form-row settings__form-row--inline">
                <label class="settings__form-checkbox">
                    <input type="checkbox" node_ref=switch_ref data-role="listen-recorder-toggle"
                        prop:checked=move || recording_on.get()
                        prop:indeterminate=move || unknown.get()
                        prop:disabled=move || switching.get() || locked.get()
                        on:change=on_switch />
                    <span>"Nahrávať dnes"</span>
                </label>
            </div>
            <p class="settings__list-meta settings__list-meta--muted" data-role="listen-recorder-state">
                {move || recorder.with(|r| recorder_state_line(r.as_ref()))}
            </p>
            <Transcription status=status toast=toast refresh=Callback::new(move |()| refresh()) />
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::listen::recorder::MicRecording;

    fn status() -> ListenStatus {
        ListenStatus {
            dante: Default::default(),
            mics: Vec::new(),
            recorder: RecorderStatus::default(),
            transcription: Default::default(),
        }
    }

    #[test]
    fn the_recorder_line_follows_the_switch() {
        let on = RecorderStatus {
            enabled: true,
            enabled_for: Some("2026-10-18".parse().unwrap()),
            root: "/opt/presenter/recordings".into(),
            mics: vec![MicRecording::off("dante-mic-1")],
        };
        assert!(
            recorder_line(&on).starts_with("Nahráva sa do /opt/presenter/recordings/2026-10-18 —")
        );
        let off = RecorderStatus {
            enabled: false,
            ..on.clone()
        };
        assert!(recorder_line(&off).starts_with("Nahrávanie je vypnuté. Zapína sa"));
        assert!(
            recorder_line(&RecorderStatus::default()).contains("nemá žiadne mikrofóny"),
            "no mic: the hint the disabled switch needs"
        );
        // the retention is the core's number, not a copy of it
        let days = format!("po {RECORDING_RETENTION_DAYS} dňoch.");
        assert!(recorder_line(&on).ends_with(&days));
        assert!(recorder_line(&off).ends_with(&days));
    }

    #[test]
    fn an_unknown_status_says_so_instead_of_reading_as_not_recording() {
        assert_eq!(
            recorder_state_line(None),
            "Stav nahrávania nie je známy.",
            "no status: not a claim about the recorder"
        );
        let known = RecorderStatus::default();
        assert_eq!(recorder_state_line(Some(&known)), recorder_line(&known));
    }

    #[test]
    fn a_hidden_card_fetches_nothing_and_forgets_what_it_held() {
        assert_eq!(tick(true, false), Tick::Fetch, "on screen: the first fetch");
        assert_eq!(tick(true, true), Tick::Fetch);
        assert_eq!(
            tick(false, true),
            Tick::Forget,
            "hidden: an old status must not greet whoever opens Settings"
        );
        assert_eq!(
            tick(false, false),
            Tick::Idle,
            "hidden, nothing held: nothing to do"
        );
    }

    #[test]
    fn one_failed_poll_keeps_the_last_status_and_two_show_nothing() {
        let first = status();
        assert_eq!(
            after_poll(None, 3, Some(first.clone())),
            (Some(first.clone()), 0)
        );
        let (kept, failures) = after_poll(Some(first.clone()), 0, None);
        assert_eq!((kept, failures), (Some(first.clone()), 1), "a blip");
        let (shown, failures) = after_poll(Some(first.clone()), 1, None);
        assert_eq!(
            (shown, failures),
            (None, 2),
            "two in a row: the badges read —"
        );
        assert_eq!(
            after_poll(None, 2, Some(first.clone())),
            (Some(first), 0),
            "back"
        );
    }
}
