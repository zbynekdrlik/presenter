//! #819: the text of the compact Resolume / Android list rows — pure, host-tested.
//!
//! The rows read these through a `Memo` of the polled status, so a status change
//! updates the badge / latency / warning text in place without rebuilding the row.

use chrono::{DateTime, Utc};
use presenter_api::devices::displays::{
    AndroidStageDisplayState, AndroidStageDisplayStatusSnapshot,
};
use presenter_api::devices::walls::{ResolumeConnectionSnapshot, ResolumeConnectionState};

use super::format_timestamp;

/// The state of a wall's badge. A row whose status has not arrived yet connects
/// when it is switched on — never a blank badge.
pub(super) fn resolume_state(
    status: Option<&ResolumeConnectionSnapshot>,
    is_enabled: bool,
) -> ResolumeConnectionState {
    match status {
        Some(status) => status.state,
        None if is_enabled => ResolumeConnectionState::Connecting,
        None => ResolumeConnectionState::Disabled,
    }
}

/// The warning line under a Resolume row.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum HostWarning {
    /// The connection keeps failing and Presenter keeps retrying.
    Retrying(String),
    /// An error reported while the state is not `error` (the text as-is).
    Error(String),
}

/// The Resolume row's warning, when the status carries an error.
pub(super) fn resolume_warning(status: Option<&ResolumeConnectionSnapshot>) -> Option<HostWarning> {
    let status = status?;
    let err = status.last_error.as_deref()?;
    if status.state != ResolumeConnectionState::Error {
        return Some(HostWarning::Error(format!("⚠ {err}")));
    }
    let failures = status.consecutive_failures;
    let noun = failures_noun(failures);
    let since = status
        .error_since
        .map(|s| format!(" od {}", format_timestamp(s)))
        .unwrap_or_default();
    Some(HostWarning::Retrying(format!(
        "⚠ Skúšam znova… ({failures} {noun}{since})"
    )))
}

/// Slovak plural of "zlyhanie": 1 zlyhanie, 2–4 zlyhania, 0 / 5+ zlyhaní.
fn failures_noun(count: u32) -> &'static str {
    match count {
        1 => "zlyhanie",
        2..=4 => "zlyhania",
        _ => "zlyhaní",
    }
}

/// The Slovak badge text of a state's token (#875 H4). The token itself stays
/// the wire's word (`data-state`, the CSS modifier); only the text is translated.
pub(super) fn state_label(state: &str) -> &'static str {
    match state {
        "connected" => "Pripojené",
        "connecting" => "Pripája sa",
        "launching" => "Spúšťa sa",
        "running" => "Beží",
        "error" => "Chyba",
        "disabled" => "Vypnuté",
        "enabled" => "Zapnuté",
        "tracking" => "Sleduje",
        "listening" => "Počúva",
        // #852 C3-9: the guest transcription's states (core `TranscriptionState`)
        "off" => "Vypnuté",
        "armed" => "Pripravené",
        "streaming" => "Prepisuje",
        "gated" => "Čaká na hlas",
        "parked" => "Odpojené — čaká na hlas",
        "reconnecting" => "Obnovuje spojenie",
        "stopped" => "Zastavené",
        _ => "Neznáme",
    }
}

/// The last response time, or a dash before the first answer.
pub(super) fn latency_text(ms: Option<f64>) -> String {
    ms.map(|ms| format!("{ms:.1} ms"))
        .unwrap_or_else(|| "—".to_string())
}

/// The state of a television's badge, like [`resolume_state`].
pub(super) fn android_state(
    status: Option<&AndroidStageDisplayStatusSnapshot>,
    is_enabled: bool,
) -> AndroidStageDisplayState {
    match status {
        Some(status) => status.state,
        None if is_enabled => AndroidStageDisplayState::Connecting,
        None => AndroidStageDisplayState::Disabled,
    }
}

/// `Last attempt … · Last success …` — a dash for an event that never happened.
pub(super) fn android_attempts(status: Option<&AndroidStageDisplayStatusSnapshot>) -> String {
    let attempt = timestamp_or_dash(status.and_then(|s| s.last_attempt));
    let success = timestamp_or_dash(status.and_then(|s| s.last_success));
    format!("Posledný pokus {attempt} · Posledný úspech {success}")
}

/// #1062: whether the row follows its display, and where the display last
/// announced itself from.
pub(super) fn android_announced(
    bound: bool,
    announced_host: Option<&str>,
    announced_at: Option<DateTime<Utc>>,
) -> String {
    match (bound, announced_host) {
        (true, Some(host)) => format!(
            "Adresu sleduje sama · naposledy ohlásená z {host} {}",
            timestamp_or_dash(announced_at)
        ),
        _ => "Ešte sa neohlásila z tejto adresy — adresa sa zatiaľ nemení sama".to_string(),
    }
}

/// The muted bookkeeping line under a row: `Updated … · Created …`.
pub(super) fn updated_created(updated_at: DateTime<Utc>, created_at: DateTime<Utc>) -> String {
    format!(
        "Upravené {} · Vytvorené {}",
        format_timestamp(updated_at),
        format_timestamp(created_at)
    )
}

fn timestamp_or_dash(at: Option<DateTime<Utc>>) -> String {
    at.map_or_else(|| "—".to_string(), format_timestamp)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolume(
        state: ResolumeConnectionState,
        error: Option<&str>,
        failures: u32,
    ) -> ResolumeConnectionSnapshot {
        ResolumeConnectionSnapshot {
            state,
            last_error: error.map(str::to_string),
            consecutive_failures: failures,
            ..ResolumeConnectionSnapshot::disabled()
        }
    }

    fn at(time: &str) -> DateTime<Utc> {
        time.parse().unwrap()
    }

    /// The text of a time in this computer's own zone.
    fn local(time: &str) -> String {
        format_timestamp(at(time))
    }

    const EARLIER: &str = "2026-12-27T06:30:05Z";
    const LATER: &str = "2026-12-27T07:45:10Z";

    #[test]
    fn a_row_without_a_status_connects_when_it_is_on() {
        use ResolumeConnectionState::{Connected, Connecting, Disabled};
        assert_eq!(
            resolume_state(Some(&resolume(Connected, None, 0)), true),
            Connected
        );
        assert_eq!(resolume_state(None, true), Connecting);
        assert_eq!(resolume_state(None, false), Disabled);

        use AndroidStageDisplayState as Display;
        let running = AndroidStageDisplayStatusSnapshot {
            state: Display::Running,
            ..AndroidStageDisplayStatusSnapshot::disabled()
        };
        assert_eq!(android_state(Some(&running), true), Display::Running);
        assert_eq!(android_state(None, true), Display::Connecting);
        assert_eq!(android_state(None, false), Display::Disabled);
    }

    #[test]
    fn a_failing_connection_says_how_often_it_retried() {
        let failing =
            |failures| resolume(ResolumeConnectionState::Error, Some("refused"), failures);
        for (failures, words) in [(1, "1 zlyhanie"), (3, "3 zlyhania"), (5, "5 zlyhaní")] {
            assert_eq!(
                resolume_warning(Some(&failing(failures))),
                Some(HostWarning::Retrying(format!("⚠ Skúšam znova… ({words})")))
            );
        }
        let mut since = failing(2);
        since.error_since = Some(at(EARLIER));
        assert_eq!(
            resolume_warning(Some(&since)),
            Some(HostWarning::Retrying(format!(
                "⚠ Skúšam znova… (2 zlyhania od {})",
                local(EARLIER)
            )))
        );
    }

    #[test]
    fn an_error_outside_the_error_state_is_shown_as_is_and_no_error_shows_nothing() {
        let slow = resolume(ResolumeConnectionState::Connecting, Some("slow"), 0);
        assert_eq!(
            resolume_warning(Some(&slow)),
            Some(HostWarning::Error("⚠ slow".into()))
        );
        let silent = resolume(ResolumeConnectionState::Error, None, 4);
        assert_eq!(resolume_warning(Some(&silent)), None);
        assert_eq!(resolume_warning(None), None);
    }

    #[test]
    fn latency_has_one_decimal_or_a_dash() {
        assert_eq!(latency_text(Some(12.345)), "12.3 ms");
        assert_eq!(latency_text(None), "—");
    }

    #[test]
    fn android_attempts_dash_out_missing_events() {
        assert_eq!(
            android_attempts(None),
            "Posledný pokus — · Posledný úspech —"
        );
        let status = AndroidStageDisplayStatusSnapshot {
            last_attempt: Some(at(EARLIER)),
            ..AndroidStageDisplayStatusSnapshot::disabled()
        };
        assert_eq!(
            android_attempts(Some(&status)),
            format!("Posledný pokus {} · Posledný úspech —", local(EARLIER))
        );
    }

    #[test]
    fn announced_line_names_the_address_or_says_it_is_manual() {
        let manual = "Ešte sa neohlásila z tejto adresy — adresa sa zatiaľ nemení sama";
        assert_eq!(
            android_announced(true, Some("tv.example"), Some(at(EARLIER))),
            format!(
                "Adresu sleduje sama · naposledy ohlásená z tv.example {}",
                local(EARLIER)
            )
        );
        assert_eq!(
            android_announced(false, Some("tv.example"), Some(at(EARLIER))),
            manual
        );
        assert_eq!(android_announced(true, None, None), manual);
    }

    #[test]
    fn updated_and_created_share_one_line() {
        assert_eq!(
            updated_created(at(LATER), at(EARLIER)),
            format!("Upravené {} · Vytvorené {}", local(LATER), local(EARLIER))
        );
    }

    #[test]
    fn every_state_reads_slovak() {
        use AndroidStageDisplayState as Display;
        use ResolumeConnectionState as Wall;
        for (state, label) in [
            (Wall::Connected.as_str(), "Pripojené"),
            (Wall::Connecting.as_str(), "Pripája sa"),
            (Wall::Error.as_str(), "Chyba"),
            (Wall::Disabled.as_str(), "Vypnuté"),
            (Display::Connecting.as_str(), "Pripája sa"),
            (Display::Launching.as_str(), "Spúšťa sa"),
            (Display::Running.as_str(), "Beží"),
            (Display::Error.as_str(), "Chyba"),
            (Display::Disabled.as_str(), "Vypnuté"),
            ("enabled", "Zapnuté"),
            ("tracking", "Sleduje"),
            ("listening", "Počúva"),
            ("off", "Vypnuté"),
            ("armed", "Pripravené"),
            ("streaming", "Prepisuje"),
            ("gated", "Čaká na hlas"),
            ("parked", "Odpojené — čaká na hlas"),
            ("reconnecting", "Obnovuje spojenie"),
            ("stopped", "Zastavené"),
        ] {
            assert_eq!(state_label(state), label, "{state}");
        }
    }
}
