//! The map of the open song: a piece for each slide, together by the parts of
//! the song. What is on the wall is red; a tap on a piece finds its slide.

use leptos::prelude::*;
use presenter_core::SlideId;

use super::slide_list::SongView;
use super::slide_list_scroll::center_slide;

/// Slides of one part that follow each other.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Part {
    name: Option<String>,
    /// The number of its first slide.
    first: usize,
    slides: Vec<SlideId>,
}

fn parts(slides: impl IntoIterator<Item = (SlideId, Option<String>)>) -> Vec<Part> {
    let mut parts = Vec::<Part>::new();
    for (index, (slide, name)) in slides.into_iter().enumerate() {
        match parts.last_mut() {
            Some(part) if part.name == name => part.slides.push(slide),
            _ => parts.push(Part {
                name,
                first: index + 1,
                slides: vec![slide],
            }),
        }
    }
    parts
}

#[component]
pub(super) fn SongMap(song: SongView) -> impl IntoView {
    let map = Memo::new(move |_| {
        song.ctx.selected_presentation.with(|shown| {
            let slides = shown.iter().flat_map(|shown| shown.slides.iter());
            parts(slides.map(|slide| (slide.id, song.part_of(slide.id))))
        })
    });
    view! {
        <nav class="map" data-role="song-map" aria-label="Mapa piesne">
            {move || map.get().into_iter().map(|part| part_view(song, part)).collect_view()}
        </nav>
    }
}

fn part_view(song: SongView, part: Part) -> impl IntoView {
    let Part {
        name,
        first,
        slides,
    } = part;
    let label = name.clone().unwrap_or_default();
    let is_live = {
        let slides = slides.clone();
        move || {
            let on = song.on_stage.get();
            on.is_some_and(|on| slides.contains(&on))
        }
    };
    let width = format!("--slides:{};", slides.len());
    let style = move || format!("{width}{}", song.style_of(name.as_deref()));
    let pieces = slides.into_iter().enumerate().map(|(index, slide)| {
        let what = format!("{label} slajd {}", first + index);
        let what = what.trim_start().to_string();
        view! {
            <button
                type="button"
                class:is-live=move || song.on_stage.get() == Some(slide)
                data-role="song-map-slide"
                aria-label=what.clone()
                title=what
                on:click=move |_| center_slide(slide)
            ></button>
        }
    });
    let pieces = pieces.collect_view();
    view! {
        <div class="map-part" class:is-live=is_live style=style data-role="song-map-part">
            <div>{pieces}</div>
            <small>{label.clone()}</small>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slides_of_one_part_that_follow_each_other_are_one_piece_of_the_map() {
        let ids: Vec<_> = (0..6).map(|_| SlideId::new()).collect();
        let names = [
            None,
            Some("Sloha 1"),
            Some("Sloha 1"),
            Some("Refrén"),
            Some("Sloha 1"),
            None,
        ];
        let slides = ids
            .iter()
            .copied()
            .zip(names.map(|name| name.map(str::to_string)));
        let found = parts(slides);
        let seen: Vec<_> = found
            .iter()
            .map(|part| (part.name.as_deref(), part.first, part.slides.len()))
            .collect();
        assert_eq!(
            seen,
            [
                (None, 1, 1),
                (Some("Sloha 1"), 2, 2),
                (Some("Refrén"), 4, 1),
                (Some("Sloha 1"), 5, 1),
                (None, 6, 1),
            ]
        );
        assert_eq!(found[1].slides, ids[1..3]);
    }

    #[test]
    fn a_song_without_slides_has_no_map() {
        assert!(parts([]).is_empty());
    }
}
