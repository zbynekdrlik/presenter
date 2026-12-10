//! #819: the text of the compact Resolume / Android list rows — pure, host-tested.
//!
//! The rows read these through a `Memo` of the polled status, so a status change
//! updates the badge / latency / warning text in place without rebuilding the row.

use super::{capitalize, format_timestamp};
use crate::api::settings::{AndroidStatusDto, ResolumeStatusDto};

/// The Resolume badge state (`connected` / `error` / `connecting` / `disabled`).
///
/// A row whose status has not arrived yet (or came back empty) shows `connecting`
/// when enabled and `disabled` when not — never a blank badge.
pub(super) fn resolume_state(status: Option<&ResolumeStatusDto>, is_enabled: bool) -> String {
    match status.map(|s| s.state.as_str()).filter(|s| !s.is_empty()) {
        Some(state) => state.to_lowercase(),
        None if is_enabled => "connecting".to_string(),
        None => "disabled".to_string(),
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
pub(super) fn resolume_warning(
    status: Option<&ResolumeStatusDto>,
    is_enabled: bool,
) -> Option<HostWarning> {
    let status = status?;
    let err = status.last_error.as_deref()?;
    if resolume_state(Some(status), is_enabled) != "error" {
        return Some(HostWarning::Error(format!("⚠ {err}")));
    }
    let failures = status.consecutive_failures;
    let noun = failures_noun(failures);
    let since = status
        .error_since
        .as_deref()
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

/// The Slovak badge text of a connection / tracker state (#875 H4). The state
/// itself stays the server's token (`data-state`, the CSS modifier); only the
/// text the operator reads is translated. An unknown token is shown as it came,
/// capitalised, rather than hidden.
pub(super) fn state_label(state: &str) -> String {
    let label = match state.to_lowercase().replace(' ', "-").as_str() {
        "connected" => "Pripojené",
        "connecting" => "Pripája sa",
        "launching" => "Spúšťa sa",
        "running" => "Beží",
        "not-ready" => "Nepripravené",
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
        _ => return capitalize(state),
    };
    label.to_string()
}

/// The last response time, or a dash before the first answer.
pub(super) fn latency_text(ms: Option<f64>) -> String {
    ms.map(|ms| format!("{ms:.1} ms"))
        .unwrap_or_else(|| "—".to_string())
}

/// The Android badge: (`settings__status--<modifier>`, label). An empty / missing
/// state falls back to Connecting / Disabled, like the Resolume row.
pub(super) fn android_state(
    status: Option<&AndroidStatusDto>,
    is_enabled: bool,
) -> (String, String) {
    let fallback = if is_enabled { "Connecting" } else { "Disabled" };
    let raw = status
        .map(|s| s.state.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback);
    (raw.to_lowercase().replace(' ', "-"), state_label(raw))
}

/// `Last attempt … · Last success …` — a dash for an event that never happened.
pub(super) fn android_attempts(status: Option<&AndroidStatusDto>) -> String {
    let attempt = timestamp_or_dash(status.and_then(|s| s.last_attempt.as_deref()));
    let success = timestamp_or_dash(status.and_then(|s| s.last_success.as_deref()));
    format!("Posledný pokus {attempt} · Posledný úspech {success}")
}

/// #1062: whether the row follows its display, and where the display last
/// announced itself from.
pub(super) fn android_announced(
    bound: bool,
    announced_host: Option<&str>,
    announced_at: Option<&str>,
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
pub(super) fn updated_created(updated_at: &str, created_at: &str) -> String {
    format!(
        "Upravené {} · Vytvorené {}",
        format_timestamp(updated_at),
        format_timestamp(created_at)
    )
}

fn timestamp_or_dash(value: Option<&str>) -> String {
    value
        .map(format_timestamp)
        .unwrap_or_else(|| "—".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Unparseable timestamps format as the raw string, so these stay deterministic in
    // any local timezone.

    fn resolume(state: &str, error: Option<&str>, failures: u32) -> ResolumeStatusDto {
        ResolumeStatusDto {
            state: state.to_string(),
            last_latency_ms: None,
            last_error: error.map(str::to_string),
            consecutive_failures: failures,
            error_since: None,
        }
    }

    fn android(state: &str) -> AndroidStatusDto {
        AndroidStatusDto {
            state: state.to_string(),
            last_attempt: None,
            last_success: None,
            last_error: None,
        }
    }

    #[test]
    fn resolume_state_is_lowercased_and_falls_back_by_enabled_flag() {
        assert_eq!(
            resolume_state(Some(&resolume("Connected", None, 0)), true),
            "connected"
        );
        assert_eq!(
            resolume_state(Some(&resolume("", None, 0)), true),
            "connecting"
        );
        assert_eq!(resolume_state(None, true), "connecting");
        assert_eq!(resolume_state(None, false), "disabled");
    }

    #[test]
    fn a_failing_connection_says_how_often_it_retried() {
        assert_eq!(
            resolume_warning(Some(&resolume("error", Some("refused"), 3)), true),
            Some(HostWarning::Retrying("⚠ Skúšam znova… (3 zlyhania)".into()))
        );
        assert_eq!(
            resolume_warning(Some(&resolume("error", Some("refused"), 1)), true),
            Some(HostWarning::Retrying("⚠ Skúšam znova… (1 zlyhanie)".into()))
        );
        let mut since = resolume("error", Some("refused"), 2);
        since.error_since = Some("raw-since".into());
        assert_eq!(
            resolume_warning(Some(&since), true),
            Some(HostWarning::Retrying(
                "⚠ Skúšam znova… (2 zlyhania od raw-since)".into()
            ))
        );
    }

    #[test]
    fn an_error_outside_the_error_state_is_shown_as_is_and_no_error_shows_nothing() {
        assert_eq!(
            resolume_warning(Some(&resolume("connecting", Some("slow"), 0)), true),
            Some(HostWarning::Error("⚠ slow".into()))
        );
        assert_eq!(
            resolume_warning(Some(&resolume("error", None, 4)), true),
            None
        );
        assert_eq!(resolume_warning(None, true), None);
    }

    #[test]
    fn latency_has_one_decimal_or_a_dash() {
        assert_eq!(latency_text(Some(12.345)), "12.3 ms");
        assert_eq!(latency_text(None), "—");
    }

    #[test]
    fn android_badge_normalises_the_server_state() {
        assert_eq!(
            android_state(Some(&android("running")), true),
            ("running".to_string(), "Beží".to_string())
        );
        assert_eq!(
            android_state(Some(&android("Not Ready")), true),
            ("not-ready".to_string(), "Nepripravené".to_string())
        );
        assert_eq!(
            android_state(Some(&android("")), false),
            ("disabled".to_string(), "Vypnuté".to_string())
        );
        assert_eq!(
            android_state(None, true),
            ("connecting".to_string(), "Pripája sa".to_string())
        );
    }

    #[test]
    fn android_attempts_dash_out_missing_events() {
        assert_eq!(
            android_attempts(None),
            "Posledný pokus — · Posledný úspech —"
        );
        let mut status = android("running");
        status.last_attempt = Some("raw-attempt".into());
        assert_eq!(
            android_attempts(Some(&status)),
            "Posledný pokus raw-attempt · Posledný úspech —"
        );
    }

    #[test]
    fn announced_line_names_the_address_or_says_it_is_manual() {
        assert_eq!(
            android_announced(true, Some("10.77.8.101"), Some("raw-at")),
            "Adresu sleduje sama · naposledy ohlásená z 10.77.8.101 raw-at"
        );
        assert_eq!(
            android_announced(false, Some("10.77.8.101"), Some("raw-at")),
            "Ešte sa neohlásila z tejto adresy — adresa sa zatiaľ nemení sama"
        );
        assert_eq!(
            android_announced(true, None, None),
            "Ešte sa neohlásila z tejto adresy — adresa sa zatiaľ nemení sama"
        );
    }

    #[test]
    fn updated_and_created_share_one_line() {
        assert_eq!(updated_created("u", "c"), "Upravené u · Vytvorené c");
    }

    #[test]
    fn five_failures_take_the_genitive_plural() {
        assert_eq!(
            resolume_warning(Some(&resolume("error", Some("refused"), 5)), true),
            Some(HostWarning::Retrying("⚠ Skúšam znova… (5 zlyhaní)".into()))
        );
    }

    #[test]
    fn every_known_state_reads_slovak_and_an_unknown_one_stays_as_sent() {
        for (state, label) in [
            ("connected", "Pripojené"),
            ("Connecting", "Pripája sa"),
            ("launching", "Spúšťa sa"),
            ("running", "Beží"),
            ("Not Ready", "Nepripravené"),
            ("error", "Chyba"),
            ("disabled", "Vypnuté"),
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
        assert_eq!(state_label("rebooting"), "Rebooting");
    }
}
