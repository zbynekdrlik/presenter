//! `s=citanie` (#1051, mockup 3): speed, the voice per translation, whether
//! the next chapter follows.

use leptos::prelude::*;
use presenter_core::bible::sermon::translation_short_code;

use super::super::sheet::Sheet;
use super::super::Study;
use super::{element, start, Track};
use crate::state::session;
use crate::state::study_audio::{
    speed_label, voices_for, voices_text, KEY_CONTINUE, KEY_SPEED, KEY_VOICES, SPEEDS,
};

fn set_speed(s: Study, speed: f64) {
    session::set_persistent(KEY_SPEED, &speed.to_string());
    s.audio.speed.set(speed);
    if let Some(media) = element(s) {
        media.set_playback_rate(speed);
    }
}

/// Another voice: stored for the translation, and the chapter asked again from
/// the verse being read.
fn set_voice(s: Study, translation: String, voice: String) {
    let same = s.audio.track.with_untracked(|track| match track {
        Track::Ready(place, audio) => place.translation == translation && audio.voice == voice,
        _ => false,
    });
    if same {
        return;
    }
    s.audio.voices.update(|stored| {
        stored.insert(translation.clone(), voice);
    });
    session::set_persistent(KEY_VOICES, &s.audio.voices.with_untracked(voices_text));
    let place = s.audio.track.with_untracked(|t| t.place().cloned());
    if let Some(place) = place.filter(|place| place.translation == translation) {
        let verse = s
            .audio
            .verse
            .get_untracked()
            .unwrap_or_else(|| s.audio.asked.get_value());
        start(s, place, verse);
    }
}

/// `s=citanie`: speed, voice per translation, the next chapter (mockup 3).
#[component]
pub(in crate::pages::study) fn ListenSheet(s: Study) -> impl IntoView {
    let p = s.audio;
    let translation = Memo::new(move |_| {
        p.track
            .with(|t| t.place().map(|place| place.translation.clone()))
            .or_else(|| s.translation())
            .unwrap_or_default()
    });
    let voices = move || {
        let code = translation.get();
        let language = s.translations.with(|list| {
            list.iter()
                .find(|t| t.code == code)
                .map(|t| t.language.clone())
        });
        p.config.with(|config| match (config, language) {
            (Some(Ok(config)), Some(language)) => voices_for(config, &language).to_vec(),
            _ => Vec::new(),
        })
    };
    let current = move || {
        p.track.with(|track| match track {
            Track::Ready(_, audio) => Some(audio.voice.clone()),
            _ => None,
        })
    };
    let title = Signal::derive(|| "Počúvanie".to_string());
    view! {
        <Sheet s=s role="study-listen-sheet" title=title modal=true>
            <div class="study-listen">
                <p class="study-listen__label">"Rýchlosť"</p>
                <div class="study-listen__row">
                    {SPEEDS
                        .into_iter()
                        .map(|speed| {
                            view! {
                                <button
                                    type="button"
                                    class="study-listen__choice"
                                    data-role="study-listen-speed"
                                    data-speed=speed.to_string()
                                    aria-pressed=move || {
                                        if (p.speed.get() - speed).abs() < 1e-9 { "true" } else { "false" }
                                    }
                                    on:click=move |_| set_speed(s, speed)
                                >
                                    {speed_label(speed)}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
                <p class="study-listen__label">
                    {move || format!("Hlas pre {}", translation_short_code(&translation.get()))}
                </p>
                <div class="study-listen__voices">
                    {move || {
                        voices()
                            .into_iter()
                            .map(|voice| {
                                let name = voice.name.clone();
                                let chosen = name.clone();
                                view! {
                                    <button
                                        type="button"
                                        class="study-listen__voice"
                                        data-role="study-listen-voice"
                                        data-voice=voice.name.clone()
                                        aria-pressed=move || {
                                            if current().as_deref() == Some(chosen.as_str()) { "true" } else { "false" }
                                        }
                                        on:click=move |_| set_voice(s, translation.get_untracked(), name.clone())
                                    >
                                        {voice.label}
                                    </button>
                                }
                            })
                            .collect_view()
                    }}
                </div>
                <label class="study-listen__toggle">
                    <input
                        type="checkbox"
                        data-role="study-listen-continue"
                        prop:checked=move || p.keep_going.get()
                        on:change=move |ev| {
                            let on = event_target_checked(&ev);
                            session::set_persistent(KEY_CONTINUE, if on { "1" } else { "0" });
                            p.keep_going.set(on);
                        }
                    />
                    <span>"Pokračovať ďalšou kapitolou"</span>
                </label>
                <p class="study-listen__note">
                    "Číta umelý hlas (prevod textu na reč). Nahrávka sa raz pripraví a ostáva v kostole na serveri."
                </p>
            </div>
        </Sheet>
    }
}
