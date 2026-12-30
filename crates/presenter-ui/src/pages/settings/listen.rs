//! Settings → "Počúvanie" (#852 C1b, spec §5.6): what the four microphones hear
//! (`listen_mics.rs`), the recorder's per-day switch and the transcription
//! (`listen_transcription.rs`). Everything shown comes from ONE poll of
//! `GET /listen/status`, every 2 s while the card is on screen (C1b-7). There is
//! no microphone to set up: which source feeds a channel is Dante patching. All
//! copy is Slovak.

use crate::components::talk::Talk;
use leptos::prelude::*;
use presenter_api::listening::{ReadListening, SwitchRecorder};
use presenter_core::listen::recorder::{RecorderStatus, RecorderToggle, RECORDING_RETENTION_DAYS};

use super::count_badge;
use super::list_card::failure_text;
use super::listen_mics::Mics;
use super::listen_transcription::Transcription;
use crate::api::call::call;
use crate::state::poll::Poll;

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

/// The switch's box shows `checked`.
fn set_switch(switch_ref: NodeRef<leptos::html::Input>, checked: bool) {
    if let Some(el) = switch_ref.get_untracked() {
        el.set_checked(checked);
    }
}

/// The recorder switch: a toast and a fresh status. Once it is answered the box shows what the server stored; when it fails, the state
/// from before the click.
fn recorder_switch<R>(
    talk: Talk,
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
                    talk.good(if enabled {
                        "Nahrávanie je zapnuté na dnešný deň."
                    } else {
                        "Nahrávanie je vypnuté."
                    });
                }
                Err(err) => {
                    set_switch(switch_ref, !enabled);
                    let message = failure_text("Nahrávanie sa nepodarilo prepnúť.", &err);
                    talk.bad(message);
                }
            }
            switching.set(false);
            refresh();
        });
    }
}

/// The Počúvanie card.
#[component]
pub fn ListenCard() -> impl IntoView {
    let talk = use_ctx!(Talk);
    let section = NodeRef::<leptos::html::Section>::new();
    let poll = Poll::of(ReadListening);
    // The operator's page keeps the settings mounted under `display: none`.
    poll.every_while(LISTEN_STATUS_REFRESH_MS, move || {
        let shown = section.get_untracked().and_then(|el| el.offset_parent());
        shown.is_some()
    });
    let status = poll.known;
    let refresh = move || poll.ask();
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
    let on_switch = recorder_switch(talk, switching, switch_ref, refresh);
    let mics = Signal::derive(move || status.with(|s| Some(s.as_ref()?.mics.len())));

    view! {
        <section class="settings__card" data-role="listen-card" node_ref=section>
            <header class="settings__card-header">
                <div>
                    <h2>"Počúvanie"</h2>
                    <p>"Mikrofóny, ktoré Presenter počúva pre prepis, preklad hosťom a nahrávky: štyri pevné kanály Dante „mic 1“ až „mic 4“. Čo do nich ide, sa zapája v Dante."</p>
                </div>
                {count_badge("listen-count", mics, ("mikrofón", "mikrofóny", "mikrofónov"))}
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
            <Transcription status=status refresh=Callback::new(move |()| refresh()) />
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::listen::recorder::MicRecording;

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
}
