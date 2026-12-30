//! Operator-header Resolume connection indicator (#564): one colored chip
//! per ENABLED Resolume host, fed by `/integrations/resolume/status` on the
//! same 5s poll cadence the settings-page status cards use (#546). Renders
//! nothing when there are no enabled hosts — a deployment with no Resolume
//! configured (e.g. the dev box) shows a clean absent state, never an empty
//! placeholder or a console error.
//!
//! Placement (#875 H1): on a desktop inside the header's Pripojenia menu
//! (`components/header_menus.rs`), which also reads every host's state through
//! the optional `report` signal; on a phone in the "Viac" sheet. Never next to
//! the Stage Output select.

use leptos::prelude::*;
use presenter_api::devices::walls::{
    ReadWalls, ResolumeConnectionState, ResolumeErrorKind, WallStatus,
};

use crate::state::poll::Poll;

const RESOLUME_STATUS_REFRESH_MS: u32 = 5_000;
/// #564 design: "red = failing >2 min" — below this, an erroring host still
/// reads yellow ("retrying"), not red ("down").
pub(crate) const FAILING_RED_AFTER_SECS: i64 = 120;

/// Which of the three dot colors a host's chip shows right now. Keyed off
/// the SERVER's authoritative connection state (never re-derived from raw
/// timestamps client-side) plus the server-computed `failing_for_secs`.
pub(crate) fn chip_dot_state(
    state: ResolumeConnectionState,
    failing_for_secs: Option<i64>,
) -> &'static str {
    match state {
        ResolumeConnectionState::Connected => "green",
        ResolumeConnectionState::Error
            if failing_for_secs.unwrap_or(0) >= FAILING_RED_AFTER_SECS =>
        {
            "red"
        }
        // The first attempt is on its way: no failure yet, but no success either.
        _ => "yellow",
    }
}

/// The cause in plain words, for the tooltip.
pub(crate) fn error_kind_label(kind: ResolumeErrorKind) -> &'static str {
    match kind {
        ResolumeErrorKind::Timeout => "vypršal čas",
        ResolumeErrorKind::ConnectRefused => "spojenie odmietnuté",
        ResolumeErrorKind::ConnectOther => "nedá sa pripojiť",
        ResolumeErrorKind::Reset => "spojenie prerušené",
        ResolumeErrorKind::Other => "požiadavka zlyhala",
    }
}

/// The drift note ("Port sa zmenil: 8090 → 8091 (zistené samo)"), only when a
/// port-drift probe actually found the host somewhere other than its
/// configured port. `None` while dialing the configured port as usual.
pub(crate) fn port_drift_note(configured_port: u16, active_port: Option<u16>) -> Option<String> {
    active_port.map(|p| format!("Port sa zmenil: {configured_port} \u{2192} {p} (zistené samo)"))
}

/// #808: shown under the missing-clips line. Presenter re-reads the Arena
/// composition only on connect, recovery, a stale id or this button.
pub(crate) const MISSING_CLIPS_HINT: &str =
    "Po úprave klipov v Arene: Nastavenia \u{2192} Načítať klipy";

/// The full tooltip text (native `title` attribute — no custom popover
/// needed for this MVP): the host's FULL label first (the visible chip text
/// ellipsizes past 12ch), then connection cause + retry countdown while
/// erroring, the configured-vs-active port drift note, and any missing
/// composition clips (#563g).
pub(crate) fn chip_tooltip(wall: &WallStatus) -> String {
    let mut lines = vec![wall.label.clone()];
    match wall.state {
        ResolumeConnectionState::Connected => lines.push("Pripojené".to_string()),
        ResolumeConnectionState::Error => {
            lines.push(match wall.last_error_kind {
                None => "Nedostupné".to_string(),
                Some(kind) => format!("Nedostupné — {}", error_kind_label(kind)),
            });
            if let Some(secs) = wall.next_retry_in_secs {
                lines.push(format!("Ďalší pokus o {secs} s"));
            }
        }
        _ => lines.push("Pripájam…".to_string()),
    }
    lines.push(format!("Nastavený port: {}", wall.configured_port));
    if let Some(note) = port_drift_note(wall.configured_port, wall.active_port) {
        lines.push(note);
    }
    if !wall.missing_clips.is_empty() {
        lines.push(format!(
            "V kompozícii chýba: {}",
            wall.missing_clips.join(", ")
        ));
        // #808: the composition is no longer re-read on a timer.
        lines.push(MISSING_CLIPS_HINT.to_string());
    }
    lines.join("\n")
}

/// One enabled host as the Pripojenia button sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostLink {
    pub label: String,
    /// `None` = not known now.
    pub state: Option<ResolumeConnectionState>,
}

/// `report`: when given, kept equal to the hosts this copy polls (the header
/// menu's summary), so nothing polls twice.
#[component]
pub fn ResolumeStatusChips(
    #[prop(optional)] report: Option<RwSignal<Vec<HostLink>>>,
) -> impl IntoView {
    // The chips move between the desktop header and the phone's "Viac" sheet when
    // a window or tablet crosses the phone width (#850 U8): these stop asking when
    // they go.
    let poll = Poll::of(ReadWalls);
    poll.every(RESOLUME_STATUS_REFRESH_MS);
    // When nobody answers the walls stay in their place, only not how they are.
    let hosts = RwSignal::new(Vec::<WallStatus>::new());
    let is_known = Memo::new(move |_| poll.known.with(Option::is_some));
    Effect::new(move |_| {
        if let Some(walls) = poll.known.get() {
            hosts.set(walls.into_iter().filter(|wall| wall.is_enabled).collect());
        }
    });
    if let Some(report) = report {
        Effect::new(move |_| {
            let links = hosts.with(|list| {
                list.iter()
                    .map(|h| HostLink {
                        label: h.label.clone(),
                        state: is_known.get().then_some(h.state),
                    })
                    .collect::<Vec<_>>()
            });
            report.set(links);
        });
    }

    view! {
        <div data-role="resolume-status-chips">
            <For
                each=move || hosts.get()
                key=|h: &WallStatus| h.host_id
                children=move |host: WallStatus| {
                    let host_id = host.host_id;
                    let status = Memo::new(move |_| {
                        hosts.with(|list| list.iter().find(|h| h.host_id == host_id).cloned())
                    });
                    let dot_state = move || {
                        status
                            .get()
                            .filter(|_| is_known.get())
                            .map(|h| chip_dot_state(h.state, h.failing_for_secs))
                            .unwrap_or("yellow")
                    };
                    let label = move || status.get().map(|h| h.label).unwrap_or_default();
                    let tooltip = move || {
                        let of_wall = |wall: WallStatus| match is_known.get() {
                            true => chip_tooltip(&wall),
                            false => format!("{}\nZisťujem stav…", wall.label),
                        };
                        status.get().map(of_wall).unwrap_or_default()
                    };
                    view! {
                        <span
                            class="status"
                            data-role="resolume-status-chip"
                            data-host-label=label
                            data-state=dot_state
                            title=tooltip
                        >
                            <span class="status-dot" data-state=dot_state aria-hidden="true"></span>
                            <span>{label}</span>
                        </span>
                    }
                }
            />
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::ResolumeHostId;
    use ResolumeConnectionState::{Connected, Connecting, Error};

    fn wall(state: ResolumeConnectionState, failing_for_secs: Option<i64>) -> WallStatus {
        WallStatus {
            host_id: ResolumeHostId::new(),
            label: "resolume-pp".to_string(),
            is_enabled: true,
            configured_port: 8090,
            active_port: None,
            port_drifted: false,
            state,
            last_success: None,
            last_latency_ms: None,
            last_error: None,
            last_error_kind: None,
            consecutive_failures: 0,
            next_retry_in_secs: None,
            failing_for_secs,
            missing_clips: Vec::new(),
        }
    }

    #[test]
    fn connected_is_green() {
        assert_eq!(chip_dot_state(Connected, None), "green");
    }

    #[test]
    fn erroring_under_two_minutes_is_yellow_not_red() {
        assert_eq!(chip_dot_state(Error, Some(119)), "yellow");
    }

    #[test]
    fn erroring_past_two_minutes_is_red() {
        assert_eq!(chip_dot_state(Error, Some(120)), "red");
        assert_eq!(chip_dot_state(Error, Some(600)), "red");
    }

    #[test]
    fn an_error_with_no_failing_duration_yet_defaults_to_yellow_not_red() {
        // Freshly transitioned into Error — error_since was just set, so the
        // server hasn't had a chance to report a non-zero failing_for_secs.
        assert_eq!(chip_dot_state(Error, None), "yellow");
    }

    #[test]
    fn connecting_is_yellow() {
        assert_eq!(chip_dot_state(Connecting, None), "yellow");
    }

    #[test]
    fn no_drift_means_no_port_note() {
        assert_eq!(port_drift_note(8090, None), None);
    }

    #[test]
    fn a_drift_names_both_ports_with_an_auto_detected_label() {
        assert_eq!(
            port_drift_note(8090, Some(8091)),
            Some("Port sa zmenil: 8090 \u{2192} 8091 (zistené samo)".to_string())
        );
    }

    #[test]
    fn error_kind_labels_are_plain_language_never_raw_wire_tokens() {
        for (kind, words) in [
            (ResolumeErrorKind::Timeout, "vypršal čas"),
            (ResolumeErrorKind::ConnectRefused, "spojenie odmietnuté"),
            (ResolumeErrorKind::ConnectOther, "nedá sa pripojiť"),
            (ResolumeErrorKind::Reset, "spojenie prerušené"),
            (ResolumeErrorKind::Other, "požiadavka zlyhala"),
        ] {
            assert_eq!(error_kind_label(kind), words);
        }
    }

    #[test]
    fn tooltip_for_a_healthy_host_has_no_error_or_drift_lines() {
        let text = chip_tooltip(&wall(Connected, None));
        assert!(text.contains("Pripojené"));
        assert!(!text.contains("Nedostupné"));
        assert!(!text.contains("Port sa zmenil"));
    }

    #[test]
    fn tooltip_for_an_error_without_a_known_cause_does_not_repeat_the_word() {
        let text = chip_tooltip(&wall(Error, Some(30)));
        assert!(text.contains("Nedostupné"), "{text}");
        assert!(!text.contains("Nedostupné — nedostupné"), "{text}");
    }

    #[test]
    fn tooltip_opens_with_the_full_host_label() {
        // The visible chip text ellipsizes past 12ch — the tooltip is where
        // a long name stays fully readable, so it must lead with the label.
        let text = chip_tooltip(&wall(Connected, None));
        assert!(text.starts_with("resolume-pp\n"), "{text}");
    }

    #[test]
    fn tooltip_for_an_erroring_host_names_the_cause_and_retry_countdown() {
        let mut d = wall(Error, Some(30));
        d.last_error_kind = Some(ResolumeErrorKind::ConnectRefused);
        d.next_retry_in_secs = Some(8);
        let text = chip_tooltip(&d);
        assert!(text.contains("spojenie odmietnuté"), "{text}");
        assert!(text.contains("Ďalší pokus o 8 s"), "{text}");
    }

    #[test]
    fn tooltip_includes_the_drift_note_when_active_port_differs() {
        let mut d = wall(Connected, None);
        d.active_port = Some(8091);
        let text = chip_tooltip(&d);
        assert!(
            text.contains("Port sa zmenil: 8090 \u{2192} 8091"),
            "{text}"
        );
    }

    #[test]
    fn tooltip_lists_missing_clips_when_present() {
        let mut d = wall(Connected, None);
        d.missing_clips = vec!["#timer".to_string(), "#song-name".to_string()];
        let text = chip_tooltip(&d);
        assert!(
            text.contains("V kompozícii chýba: #timer, #song-name"),
            "{text}"
        );
        assert!(text.ends_with(MISSING_CLIPS_HINT), "{text}");
    }

    #[test]
    fn tooltip_has_no_refresh_hint_without_missing_clips() {
        let text = chip_tooltip(&wall(Connected, None));
        assert!(!text.contains(MISSING_CLIPS_HINT), "{text}");
    }
}
