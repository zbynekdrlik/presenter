//! The six boxes of a worship layout: part, song and words, now and next. The
//! layouts say whose names stand in the song boxes and what is around; where the
//! boxes are is in `stage.css` and is the owner's decision.

use leptos::html::Div;
use leptos::prelude::*;
use presenter_core::{StageDisplaySlide, StageDisplaySnapshot};

use super::api_text::{slide_api_lines, ApiLines};
use crate::state::stage::StageContext;
use crate::utils::autofit::autofit_effect;
use crate::utils::color::group_pill_style;
use crate::utils::text::break_if_long;

/// The largest letters of the words now, of the next ones, and of a part or a song.
const NOW_MAX_FONT: f64 = 800.0;
const NEXT_MAX_FONT: f64 = 500.0;
const LABEL_MAX_FONT: f64 = 200.0;
/// A line longer than this is broken in two.
const LONG_LINE: usize = 26;

#[derive(Clone, Copy)]
enum When {
    Now,
    Next,
}

impl When {
    fn slide(self, shown: &StageDisplaySnapshot) -> Option<&StageDisplaySlide> {
        match self {
            Self::Now => shown.current.as_ref(),
            Self::Next => shown.next.as_ref(),
        }
    }
}

/// `is_api`: the words are an outside program's, in the language the operator
/// chose (#799).
#[component]
pub fn WorshipBoxes(
    #[prop(into)] song: Signal<String>,
    #[prop(into)] next_song: Signal<String>,
    #[prop(optional)] is_api: bool,
) -> impl IntoView {
    view! {
        {part_box("stage__current-group", "current-group", When::Now)}
        {song_box("stage__current-song", "current-song", song)}
        {words_box("stage__current-slide", "current-slide", When::Now, is_api)}
        {part_box("stage__next-group", "next-group", When::Next)}
        {song_box("stage__next-song", "next-song", next_song)}
        {words_box("stage__next-slide", "next-slide", When::Next, is_api)}
    }
}

/// What `read` finds in what is on the stage, or nothing.
fn shown(
    read: impl Fn(&StageDisplaySnapshot) -> Option<String> + Send + Sync + 'static,
) -> Signal<String> {
    let snapshot = use_ctx!(StageContext).snapshot;
    Signal::derive(move || snapshot.with(|now| now.as_ref().and_then(&read).unwrap_or_default()))
}

fn part_box(class: &'static str, name: &'static str, when: When) -> impl IntoView {
    let element = NodeRef::<Div>::new();
    let part = shown(move |now| when.slide(now)?.group.clone());
    let style = shown(move |now| Some(group_pill_style(when.slide(now)?.group_color.as_ref()?)));
    autofit_effect(element, LABEL_MAX_FONT, move || part.get());
    view! {
        <div class=class>
            <span class="stage__debug-label">{name}</span>
            <div node_ref=element class="stage__group-pill" style=style>
                {part}
            </div>
        </div>
    }
}

fn song_box(class: &'static str, name: &'static str, song: Signal<String>) -> impl IntoView {
    let element = NodeRef::<Div>::new();
    autofit_effect(element, LABEL_MAX_FONT, move || song.get());
    view! {
        <div class=class>
            <span class="stage__debug-label">{name}</span>
            <div node_ref=element class="stage__song-name-text">
                {song}
            </div>
        </div>
    }
}

fn words_box(class: &'static str, name: &'static str, when: When, is_api: bool) -> impl IntoView {
    let element = NodeRef::<Div>::new();
    let max_font = match when {
        When::Now => NOW_MAX_FONT,
        When::Next => NEXT_MAX_FONT,
    };
    let words = shown(move |now| {
        let slide = when.slide(now);
        Some(match is_api {
            true => api_words(slide_api_lines(slide, now.text_mode)),
            false => own_words(slide?),
        })
    });
    autofit_effect(element, max_font, move || words.get());
    view! {
        <div class=class>
            <span class="stage__debug-label">{name}</span>
            <div node_ref=element class="stage__slide-text">
                {words}
            </div>
        </div>
    }
}

/// The words written for the stage, else those of the wall.
fn own_words(slide: &StageDisplaySlide) -> String {
    let words = match slide.stage.is_empty() {
        true => &slide.main,
        false => &slide.stage,
    };
    break_if_long(words.clone(), LONG_LINE)
}

/// Each line is broken on its own: `break_if_long` leaves a text of more lines
/// alone, and two languages are two lines.
fn api_words(lines: ApiLines) -> String {
    lines
        .map_lines(|line| break_if_long(line, LONG_LINE))
        .joined()
}
