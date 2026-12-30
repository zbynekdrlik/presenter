//! Operator-header AI connection indicator (#598): mirrors the Resolume
//! connection chip (`components/resolume_status.rs`, #564) so a broken AI
//! backend is visible up front instead of only being discovered when a live
//! verse request silently fails to arrive mid-event (2026-07-26).
//!
//! What it shows: `ok`, `unavailable` (the AI does not answer, does not have our
//! model or refuses the key), `last_call_failed` (it answers, one call did not
//! work out, #784) and `checking` (not known).
//!
//! Placement (#875 H1): on a desktop inside the header's Pripojenia menu, right
//! after `<ResolumeStatusChips />`, reporting its state through the optional
//! `report` signal; on a phone in the "Viac" sheet. Never next to the Stage
//! Output select.

use leptos::prelude::*;

use crate::state::poll::Poll;
use presenter_api::assistant::{AiStatus, ReadAiStatus};

const AI_STATUS_REFRESH_MS: u32 = 5_000;

pub(crate) fn ai_chip_state(status: Option<&AiStatus>) -> &'static str {
    match status {
        None => "checking",
        Some(now) if now.connected => "ok",
        Some(now) if now.last_call_failed => "last_call_failed",
        Some(_) => "unavailable",
    }
}

/// The chip's visible text — Slovak, matching the existing operator copy.
pub(crate) fn ai_chip_label(state: &str) -> &'static str {
    match state {
        "ok" => "AI: pripojené",
        "last_call_failed" => "AI: posledné volanie zlyhalo",
        "unavailable" => "AI nedostupná",
        _ => "AI: kontrolujem…",
    }
}

/// Dot color: green when connected, yellow while genuinely unknown OR after a
/// single last-call failure (attention, not a full outage — #784), red for a
/// confirmed outage.
pub(crate) fn ai_chip_dot(state: &str) -> &'static str {
    match state {
        "ok" => "green",
        "checking" | "last_call_failed" => "yellow",
        _ => "red",
    }
}

/// Tooltip text — names the state and tells the operator the chip is clickable
/// straight through to the AI panel.
pub(crate) fn ai_chip_tooltip(state: &str) -> &'static str {
    match state {
        "ok" => "AI je pripojená. Kliknutím otvoríš AI panel.",
        "last_call_failed" => {
            "Posledné AI volanie zlyhalo, ale AI je dostupná. Kliknutím otvoríš AI panel."
        }
        "unavailable" => "AI je nedostupná. Kliknutím otvoríš AI panel.",
        _ => "Zisťujem stav AI…",
    }
}

/// `report`: when given, kept equal to this chip's state (`ai_chip_state`), so
/// the header's Pripojenia button needs no poll of its own.
#[component]
pub fn AiStatusChip(#[prop(optional)] report: Option<RwSignal<&'static str>>) -> impl IntoView {
    // The chips move between the desktop header and the phone's "Viac" sheet when
    // a window or tablet crosses the phone width (#850 U8): this one stops asking
    // when it goes.
    let poll = Poll::of(ReadAiStatus);
    poll.every(AI_STATUS_REFRESH_MS);
    let status = poll.known;

    let state = move || status.with(|s| ai_chip_state(s.as_ref()));
    if let Some(report) = report {
        Effect::new(move |_| report.set(state()));
    }
    let label = move || ai_chip_label(state());
    // Why it does not work (#764). The server's sentence about the last call is
    // whole; the other ones are only the reason.
    let tooltip = move || {
        status.with(|s| {
            let st = ai_chip_state(s.as_ref());
            let concrete = s
                .as_ref()
                .and_then(|r| r.error.as_deref())
                .filter(|e| !e.is_empty());
            match (st, concrete) {
                ("unavailable", Some(err)) => {
                    format!("AI je nedostupná: {err}. Kliknutím otvoríš AI panel.")
                }
                ("last_call_failed", Some(err)) => {
                    format!("{err}. Kliknutím otvoríš AI panel.")
                }
                _ => ai_chip_tooltip(st).to_string(),
            }
        })
    };

    view! {
        <a
            class="ws-row status"
            data-role="ai-status-chip"
            data-state=state
            title=tooltip
            href="/ui/operator/ai"
        >
            <span class="status-dot" data-state=move || ai_chip_dot(state()) aria-hidden="true"></span>
            <span>{label}</span>
        </a>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ai_that_answers_is_not_said_to_be_down_for_one_failed_call() {
        let state = |connected, last_call_failed| {
            ai_chip_state(Some(&AiStatus {
                connected,
                error: (!connected).then(|| "why".to_string()),
                last_call_failed,
                model_valid: true,
            }))
        };
        assert_eq!(state(true, false), "ok");
        assert_eq!(state(false, true), "last_call_failed");
        assert_eq!(state(false, false), "unavailable");
        assert_eq!(ai_chip_state(None), "checking");
    }

    #[test]
    fn labels_are_slovak_and_state_specific() {
        assert_eq!(ai_chip_label("ok"), "AI: pripojené");
        assert_eq!(ai_chip_label("unavailable"), "AI nedostupná");
        assert_eq!(
            ai_chip_label("last_call_failed"),
            "AI: posledné volanie zlyhalo"
        );
        assert_eq!(ai_chip_label("checking"), "AI: kontrolujem…");
    }

    #[test]
    fn dot_colors_by_state() {
        assert_eq!(ai_chip_dot("ok"), "green");
        assert_eq!(ai_chip_dot("checking"), "yellow");
        // #784: a single last-call failure is attention (yellow), not a full
        // outage (red).
        assert_eq!(ai_chip_dot("last_call_failed"), "yellow");
        assert_eq!(ai_chip_dot("unavailable"), "red");
    }

    #[test]
    fn tooltip_names_the_state_and_the_click_target() {
        assert!(ai_chip_tooltip("unavailable").contains("nedostupná"));
        assert!(ai_chip_tooltip("last_call_failed").contains("zlyhalo"));
        for state in ["ok", "unavailable", "last_call_failed"] {
            assert!(ai_chip_tooltip(state).contains("AI panel"));
        }
    }
}
