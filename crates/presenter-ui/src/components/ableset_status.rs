//! The header's warning that nobody confirms AbleSet's song (#1095).
//!
//! A slide note from Ableton carries only its slide number. Which song it
//! belongs to comes from AbleSet, about four times a second; when AbleSet does
//! not answer, the notes run under the last known song, and the operator could
//! not see that. Presenter itself cannot know the right song then, so it says
//! so where the operator looks: in the top row, next to Pripojenia, on a phone
//! right under the header. Nothing is shown while the song is confirmed or the
//! integration is off.
//!
//! Mounted once for both shells (`header.rs`), so it polls once.

use leptos::prelude::*;
use presenter_core::AbleSetStatusSnapshot;

use crate::api::settings::get_ableset_status;
use crate::components::ai_status::is_stale;

const REFRESH_MS: u32 = 2_000;

/// A song not confirmed for this long is a warning. Even a setlist of 1.6 MB
/// over a lossy network is read in under 3 s, so a working AbleSet never gets
/// near it.
const UNCONFIRMED_MS: u64 = 5_000;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Unconfirmed {
    seconds: u64,
    /// The song the notes run under, if any is known.
    song: Option<String>,
}

/// The warning a status asks for. The age is only there while the integration
/// is on and followed.
fn unconfirmed(status: &AbleSetStatusSnapshot) -> Option<Unconfirmed> {
    let age = status.confirmation_age_ms?;
    (status.enabled && status.tracking && age >= UNCONFIRMED_MS).then(|| Unconfirmed {
        seconds: age / 1000,
        song: status.last_song.as_ref().map(|song| song.name.clone()),
    })
}

fn tooltip(warning: &Unconfirmed) -> String {
    let seconds = warning.seconds;
    let under = match &warning.song {
        Some(song) => format!("Snímky idú pod poslednou známou piesňou: {song}."),
        None => "Posledná pieseň nie je známa, snímky sa nezobrazia.".to_string(),
    };
    format!("AbleSet už {seconds} s nepotvrdil, ktorá pieseň hrá. {under}")
}

#[component]
pub fn AbleSetStatusChip() -> impl IntoView {
    let warning = RwSignal::new(None::<Unconfirmed>);
    let failures = RwSignal::new(0u32);
    let in_flight = RwSignal::new(false);

    let poll = move || {
        if in_flight.get_untracked() {
            return;
        }
        in_flight.set(true);
        leptos::task::spawn_local(async move {
            let answer = get_ableset_status().await;
            // The header may have unmounted while this answer was on its way.
            if in_flight.try_get_untracked().is_none() {
                return;
            }
            in_flight.set(false);
            match answer {
                Ok(status) => {
                    failures.set(0);
                    warning.set(unconfirmed(&status));
                }
                // One failed poll is a blip. Two: the server itself does not
                // answer, which is not AbleSet's fault.
                Err(_) => {
                    failures.update(|count| *count += 1);
                    if is_stale(failures.get_untracked()) {
                        warning.set(None);
                    }
                }
            }
        });
    };
    poll();
    // Dropped with the owner, which cancels it.
    let interval = gloo_timers::callback::Interval::new(REFRESH_MS, poll);
    StoredValue::new_local(interval);

    view! {
        <Show when=move || warning.with(Option::is_some)>
            <span
                class="operator__ableset-chip"
                data-role="ableset-status-chip"
                role="status"
                title=move || warning.with(|w| w.as_ref().map(tooltip).unwrap_or_default())
            >
                <span class="operator__ableset-dot" aria-hidden="true"></span>
                <span class="operator__ableset-label">"AbleSet: pieseň neoverená"</span>
            </span>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(json: &str) -> AbleSetStatusSnapshot {
        let common = r#""followEnabled":false,"host":"x","httpPort":80,"oscPort":1,
            "libraryName":"L","songPrefixLength":3"#;
        serde_json::from_str(&format!("{{{common},{json}}}")).unwrap()
    }

    /// When it warns is the server's decision; an Ableton PC that is switched
    /// off leaves the age growing for days, and is no warning.
    #[test]
    fn only_slides_under_a_song_nobody_confirms_are_a_warning() {
        for (unconfirmed_song, seconds) in [(true, Some(138)), (false, None)] {
            let status = status(&format!(
                r#""enabled":true,"tracking":true,"confirmationAgeMs":138200,
                "songUnconfirmed":{unconfirmed_song}"#
            ));
            let shown = unconfirmed(&status).map(|warning| warning.seconds);
            assert_eq!(shown, seconds, "{unconfirmed_song}");
        }
    }

    #[test]
    fn switched_off_or_an_older_server_never_warns() {
        for json in [
            r#""enabled":false,"tracking":false"#,
            r#""enabled":true,"tracking":true"#,
            r#""enabled":true,"tracking":true,"confirmationAgeMs":60000"#,
        ] {
            assert_eq!(unconfirmed(&status(json)), None, "{json}");
        }
    }

    #[test]
    fn the_tooltip_names_the_song_the_slides_run_under() {
        let known = status(
            r#""enabled":true,"tracking":true,"confirmationAgeMs":12700,"songUnconfirmed":true,
            "lastSong":{"name":"125 Alpha","prefix":"125"}"#,
        );
        let text = tooltip(&unconfirmed(&known).unwrap());
        assert!(
            text.contains("už 12 s") && text.contains("125 Alpha"),
            "{text}"
        );
        let unknown = status(
            r#""enabled":true,"tracking":true,"confirmationAgeMs":9000,"songUnconfirmed":true"#,
        );
        let text = tooltip(&unconfirmed(&unknown).unwrap());
        assert!(text.contains("nie je známa"), "{text}");
    }
}
