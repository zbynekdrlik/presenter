//! Settings → "Počúvanie": the four microphones (#933, #852 28.11), the mono RX
//! channels `mic 1` … `mic 4` of Presenter's own Dante device. What feeds them is
//! Dante patching, never a setting, so this part of the card only SHOWS them: the
//! device's line, then per mic its name, channel, state badge, health and recorder
//! lines, all from the card's one `GET /listen/status` poll. All copy is Slovak.

use leptos::prelude::*;
use presenter_core::listen::mics::Mic;
use presenter_core::listen::recorder::{MicRecording, RecordingState};
use presenter_core::listen::status::{DanteState, DanteStatus, ListenStatus, MicState, MicStatus};

/// Audio bytes per second of a recording (16 kHz mono s16).
const RECORDING_BYTES_PER_SEC: u64 = 32_000;

/// The Dante device's line: what runs, or why nothing does.
fn dante_line(dante: &DanteStatus) -> String {
    let device = dante.device.as_deref().unwrap_or("?");
    match dante.state {
        DanteState::NotStarted => String::new(),
        DanteState::NoInterface => format!("Dante: {}", dante.error.as_deref().unwrap_or_default()),
        DanteState::Running => format!(
            "Dante: zariadenie {device} beží na {} — kanály „mic 1“ až „mic 4“, zdroj sa zapája v Dante.",
            dante.interface.as_deref().unwrap_or("?")
        ),
        DanteState::Retrying => format!(
            "Dante: zariadenie {device} nebeží — skúšam znova. {}",
            dante.error.as_deref().unwrap_or_default()
        ),
    }
}

/// A mic's badge: (CSS state modifier, Slovak text, `data-state`).
fn mic_badge(state: Option<MicState>) -> (&'static str, &'static str, &'static str) {
    match state {
        Some(MicState::Receiving) => ("live", "prijíma", "receiving"),
        Some(MicState::NoAudio) => ("not-broadcasting", "žiadny zvuk", "no_audio"),
        Some(MicState::Waiting) => ("checking", "čaká na zvuk", "waiting"),
        None => ("unknown", "—", "unknown"),
    }
}

/// One decimal, Slovak comma.
fn decimal(value: f32) -> String {
    format!("{value:.1}").replace('.', ",")
}

/// A mic's health line (spec §5.4).
fn health_line(mic: &MicStatus) -> String {
    if mic.packets == 0 {
        return "Zatiaľ žiadny zvuk z Dante.".to_string();
    }
    let mut parts = Vec::new();
    if let Some(level) = mic.level_dbfs {
        let voice = if mic.voiced { "● hlas" } else { "○ ticho" };
        parts.push(format!("{} dBFS {voice}", decimal(level)));
    }
    parts.push(format!(
        "výpadky {} · resync {}",
        mic.lost_packets, mic.resyncs
    ));
    if let Some(age) = mic.last_packet_age_ms {
        parts.push(format!(
            "posledný zvuk pred {} s",
            decimal(age as f32 / 1000.0)
        ));
    }
    if let Some(sender) = &mic.sender {
        parts.push(format!("od {sender}"));
    }
    parts.join(" · ")
}

/// Minutes:seconds and megabytes of audio in `bytes`.
fn audio_size(bytes: u64) -> String {
    let seconds = bytes / RECORDING_BYTES_PER_SEC;
    let megabytes = decimal(bytes as f32 / 1_000_000.0);
    format!("{}:{:02} · {megabytes} MB", seconds / 60, seconds % 60)
}

/// A mic's recorder line; empty when there is nothing to say.
fn recording_line(rec: &MicRecording) -> String {
    let file = rec
        .file
        .as_deref()
        .and_then(|path| path.rsplit('/').next())
        .unwrap_or_default();
    match rec.state {
        RecordingState::Recording => format!(
            "Nahráva: {file} · {} · zahodené rámce {}",
            audio_size(rec.bytes),
            rec.dropped_frames
        ),
        RecordingState::Waiting => "Nahrávanie: čaká na zvuk.".to_string(),
        RecordingState::Error => {
            "Nahrávanie zlyhalo — ďalší pokus o pár minút (najneskôr o hodinu).".to_string()
        }
        RecordingState::Off if rec.file.is_some() => {
            format!("Posledná nahrávka: {file} · {}", audio_size(rec.bytes))
        }
        RecordingState::Off => String::new(),
    }
}

/// The microphones to list: those of this status; without one the last known ones
/// stay, with a "—" instead of a state.
fn listed(now: Option<&[MicStatus]>, before: Option<&Vec<Mic>>) -> Vec<Mic> {
    match now {
        Some(mics) => mics.iter().map(|m| m.mic.clone()).collect(),
        None => before.cloned().unwrap_or_default(),
    }
}

/// One microphone, read-only: what changes comes through `Memo`s over the one
/// status signal, so a poll never rebuilds the row.
fn mic_row(mic: Mic, status: RwSignal<Option<ListenStatus>>) -> impl IntoView {
    let id = mic.id;
    let health = {
        let id = id.clone();
        Memo::new(move |_| {
            status.with(|s| {
                s.as_ref()
                    .and_then(|s| s.mics.iter().find(|m| m.mic.id == id).cloned())
            })
        })
    };
    let recording = {
        let id = id.clone();
        Memo::new(move |_| {
            status.with(|s| {
                s.as_ref()
                    .and_then(|s| s.recorder.mics.iter().find(|r| r.id == id).cloned())
            })
        })
    };
    let badge = move || mic_badge(health.with(|h| h.as_ref().map(|h| h.state)));
    let text =
        move |f: fn(&MicStatus) -> String| health.with(|h| h.as_ref().map(f).unwrap_or_default());
    let warning = move || {
        let error = recording.with(|r| r.as_ref().and_then(|r| r.error.clone()));
        error.map(|error| {
            view! {
                <p class="settings__list-meta settings__list-meta--warning"
                    data-role="listen-error">{format!("⚠ {error}")}</p>
            }
        })
    };
    view! {
        <li class="settings__list-item" data-role="listen-mic" data-id=id.clone()>
            <div class="settings__list-summary">
                <div class="settings__list-primary">
                    <div class="settings__list-title">
                        <span class="settings__host-label">{mic.name}</span>
                    </div>
                    <p class="settings__list-line">
                        <span class="settings__host-addr" data-role="listen-channel">
                            {format!("kanál Dante „{}“", mic.channel)}
                        </span>
                        <span class=move || format!("settings__status settings__status--{}", badge().0)
                            data-role="listen-state" data-state=move || badge().2>{move || badge().1}</span>
                        <span class="settings__list-aside" data-role="listen-config">
                            {format!("id {id}")}
                        </span>
                    </p>
                    <p class="settings__list-meta settings__list-meta--muted" data-role="listen-health">
                        {move || text(health_line)}
                    </p>
                    <p class="settings__list-meta settings__list-meta--muted" data-role="listen-recording">
                        {move || recording.with(|r| r.as_ref().map(recording_line).unwrap_or_default())}
                    </p>
                    {warning}
                </div>
            </div>
        </li>
    }
}

/// The device's line and the microphones.
#[component]
pub(super) fn Mics(status: RwSignal<Option<ListenStatus>>) -> impl IntoView {
    let mics =
        Memo::new(move |before| status.with(|s| listed(s.as_ref().map(|s| &s.mics[..]), before)));
    view! {
        <p class="settings__list-meta" data-role="listen-dante">
            {move || status.with(|s| s.as_ref().map(|s| dante_line(&s.dante)).unwrap_or_default())}
        </p>
        <Show when=move || mics.with(|mics| !mics.is_empty())>
            <ul class="settings__list" data-role="listen-mics">
                <For each=move || mics.get() key=|mic| mic.id.clone() let:mic>
                    {mic_row(mic, status)}
                </For>
            </ul>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::listen::mics::fixed_mics;

    fn receiving() -> MicStatus {
        MicStatus {
            mic: fixed_mics().remove(0),
            state: MicState::Receiving,
            sender: Some("Mic 1@stagebox-1 (prijíma)".into()),
            packets: 936,
            packets_per_sec: 50.0,
            last_packet_age_ms: Some(120),
            lost_packets: 1,
            resyncs: 0,
            frames_out: 187,
            level_dbfs: Some(-9.03),
            voiced: true,
        }
    }

    #[test]
    fn the_health_line_reads_the_status_in_slovak() {
        assert_eq!(
            health_line(&receiving()),
            "-9,0 dBFS ● hlas · výpadky 1 · resync 0 · posledný zvuk pred 0,1 s · \
             od Mic 1@stagebox-1 (prijíma)"
        );
        let waiting = MicStatus {
            packets: 0,
            ..receiving()
        };
        assert_eq!(health_line(&waiting), "Zatiaľ žiadny zvuk z Dante.");
        assert_eq!(
            mic_badge(Some(MicState::NoAudio)),
            ("not-broadcasting", "žiadny zvuk", "no_audio")
        );
        assert_eq!(mic_badge(None).1, "—", "no status: no claim");
    }

    #[test]
    fn without_a_status_the_known_microphones_stay_listed() {
        assert_eq!(listed(None, None), vec![], "nothing was heard yet");
        let known = listed(Some(&[receiving()]), None);
        assert_eq!(known, vec![fixed_mics().remove(0)]);
        assert_eq!(listed(None, Some(&known)), known);
        assert_eq!(
            listed(Some(&[]), Some(&known)),
            vec![],
            "a server that says it has none has none"
        );
    }

    #[test]
    fn a_mics_recorder_line_follows_its_state() {
        let mut rec = MicRecording {
            id: "dante-mic-1".into(),
            state: RecordingState::Recording,
            file: Some("/opt/presenter/recordings/2026-10-18/dante-mic-1_194205.wav".into()),
            bytes: 2_400_000,
            dropped_frames: 0,
            error: None,
        };
        assert_eq!(
            recording_line(&rec),
            "Nahráva: dante-mic-1_194205.wav · 1:15 · 2,4 MB · zahodené rámce 0"
        );
        rec.state = RecordingState::Off;
        assert_eq!(
            recording_line(&rec),
            "Posledná nahrávka: dante-mic-1_194205.wav · 1:15 · 2,4 MB"
        );
        rec.state = RecordingState::Waiting;
        assert_eq!(recording_line(&rec), "Nahrávanie: čaká na zvuk.");
        rec.state = RecordingState::Error;
        assert!(recording_line(&rec).starts_with("Nahrávanie zlyhalo"));
        rec.state = RecordingState::Off;
        rec.file = None;
        assert_eq!(recording_line(&rec), "");
    }

    #[test]
    fn the_dante_line_names_the_device_and_why_it_does_not_run() {
        let mut dante = DanteStatus::default();
        assert_eq!(dante_line(&dante), "", "not started: nothing to say");
        dante = DanteStatus {
            state: DanteState::Running,
            device: Some("presenter-listen".into()),
            interface: Some("enp2s0.70".into()),
            error: None,
        };
        assert_eq!(
            dante_line(&dante),
            "Dante: zariadenie presenter-listen beží na enp2s0.70 — kanály „mic 1“ až „mic 4“, zdroj sa zapája v Dante."
        );
        dante.state = DanteState::Retrying;
        dante.error = Some("no such interface".into());
        assert!(dante_line(&dante).ends_with("skúšam znova. no such interface"));
        dante.state = DanteState::NoInterface;
        dante.error = Some("Na tomto počítači nie je nastavené rozhranie Dante.".into());
        assert_eq!(
            dante_line(&dante),
            "Dante: Na tomto počítači nie je nastavené rozhranie Dante."
        );
    }
}
