//! The header's warnings that Ableton does not show the right slides: in the top
//! row, next to Pripojenia, on a phone right under the header. One at a time.
//!
//! Its notes cannot be heard (#1142): the songs change and no slide comes.
//!
//! Nobody confirms AbleSet's song (#1095). A slide note carries only its slide
//! number. Which song it belongs to comes from AbleSet, about four times a second;
//! when AbleSet does not answer, the notes run under the last known song, and
//! Presenter itself cannot know the right one. Nothing is shown while the song is
//! confirmed, while no slide comes (an Ableton PC that is off), or with the
//! integration off.
//!
//! When the server itself does not answer, which is not Ableton's fault, nothing is
//! shown.

use leptos::prelude::*;
use presenter_core::AbleSetStatusSnapshot;

use crate::state::app_context::AppContext;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Warning {
    Unheard {
        why: String,
    },
    Unconfirmed {
        seconds: u64,
        /// The song the notes run under, if any is known.
        song: Option<String>,
    },
}

impl Warning {
    /// The warning a status asks for; when, is the server's decision.
    fn of(status: &AbleSetStatusSnapshot) -> Option<Self> {
        if let Some(why) = status.notes_unheard.clone() {
            return Some(Self::Unheard { why });
        }
        let age = status.confirmation_age_ms?;
        status.song_unconfirmed.then(|| Self::Unconfirmed {
            seconds: age / 1000,
            song: status.last_song.as_ref().map(|song| song.name.clone()),
        })
    }

    const fn words(&self) -> &'static str {
        match self {
            Self::Unheard { .. } => "Ableton: noty neprichádzajú",
            Self::Unconfirmed { .. } => "AbleSet: pieseň neoverená",
        }
    }

    fn tooltip(&self) -> String {
        let (seconds, song) = match self {
            Self::Unheard { why } => return why.clone(),
            Self::Unconfirmed { seconds, song } => (seconds, song),
        };
        let under = match song {
            Some(song) => format!("Slajdy idú pod poslednou známou piesňou: {song}."),
            None => "Posledná pieseň nie je známa, slajdy sa nezobrazia.".to_string(),
        };
        format!("AbleSet už {seconds} s nepotvrdil, ktorá pieseň hrá. {under}")
    }
}

#[component]
pub fn AbleSetStatusChip() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let known = ctx.ableton.now.known;
    let warning = Memo::new(move |_| known.with(|status| Warning::of(status.as_ref()?)));
    let shown = move |of: fn(&Warning) -> String| {
        warning.with(|warning| warning.as_ref().map(of).unwrap_or_default())
    };

    view! {
        <Show when=move || warning.with(Option::is_some)>
            <span
                class="bar-warning"
                data-role="ableset-status-chip"
                role="status"
                title=move || shown(Warning::tooltip)
            >
                <span class="status-dot" data-state="yellow" aria-hidden="true"></span>
                <span>{move || shown(|warning| warning.words().to_string())}</span>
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
            let shown = Warning::of(&status).map(|warning| match warning {
                Warning::Unconfirmed { seconds, .. } => seconds,
                Warning::Unheard { why } => panic!("{why}"),
            });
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
            assert_eq!(Warning::of(&status(json)), None, "{json}");
        }
    }

    #[test]
    fn the_tooltip_names_the_song_the_slides_run_under() {
        let known = status(
            r#""enabled":true,"tracking":true,"confirmationAgeMs":12700,"songUnconfirmed":true,
            "lastSong":{"name":"125 Alpha","prefix":"125"}"#,
        );
        let text = Warning::of(&known).unwrap().tooltip();
        assert!(
            text.contains("už 12 s") && text.contains("125 Alpha"),
            "{text}"
        );
        let unknown = status(
            r#""enabled":true,"tracking":true,"confirmationAgeMs":9000,"songUnconfirmed":true"#,
        );
        let text = Warning::of(&unknown).unwrap().tooltip();
        assert!(text.contains("nie je známa"), "{text}");
    }

    /// Without a note no song would help.
    #[test]
    fn notes_nobody_hears_are_said_before_the_song() {
        let deaf = status(
            r#""enabled":true,"tracking":true,"confirmationAgeMs":9000,"songUnconfirmed":true,
            "notesUnheard":"Port 1 sa nedá použiť, zadaj iný""#,
        );
        let warning = Warning::of(&deaf).unwrap();
        assert_eq!(warning.words(), "Ableton: noty neprichádzajú");
        assert_eq!(warning.tooltip(), "Port 1 sa nedá použiť, zadaj iný");
    }
}
