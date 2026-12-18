//! The place sheet's photos (#1089): a strip of large thumbnails and an
//! in-app full-screen viewer (swipe = scroll-snap, pinch-zoom, caption,
//! author, licence, one small "zdroj" link). A photo never opens the
//! Wikimedia page (owner 17.12.2026: "obrázok ktorý keď otvorím tak čistý
//! bordel").

use leptos::html::Div;
use leptos::prelude::*;
use presenter_core::bible::place_story::ArticlePhoto;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

/// The shown photo follows the swipe: its own listener, removed when the
/// viewer goes (no `on:scroll`: Leptos leaves its listener on the element,
/// and a queued scroll would call a dropped closure, `bible-study.md`).
fn follow_swipe(el: web_sys::Element, shown: RwSignal<usize>) {
    let track = el.clone();
    let handler = Closure::<dyn Fn()>::new(move || {
        let width = f64::from(track.client_width().max(1));
        let at = (f64::from(track.scroll_left()) / width).round().max(0.0) as usize;
        let _ = shown.try_set(at);
    });
    if el
        .add_event_listener_with_callback("scroll", handler.as_ref().unchecked_ref())
        .is_err()
    {
        return;
    }
    let held = StoredValue::new_local(Some((el, handler)));
    on_cleanup(move || {
        if let Some((el, handler)) = held.try_update_value(Option::take).flatten() {
            let _ =
                el.remove_event_listener_with_callback("scroll", handler.as_ref().unchecked_ref());
        }
    });
}

/// The strip and, when one is tapped, the viewer.
#[component]
pub(super) fn PhotoStrip(#[prop(into)] photos: Signal<Vec<ArticlePhoto>>) -> impl IntoView {
    let open = RwSignal::new(None::<usize>);
    let strip = move || {
        photos
            .get()
            .into_iter()
            .enumerate()
            .map(|(at, photo)| {
                let caption = photo.caption.clone();
                let label = photo.caption.clone();
                view! {
                    <button
                        type="button"
                        class="study-photos__item"
                        data-role="place-photo"
                        aria-label=label
                        on:click=move |_| open.set(Some(at))
                    >
                        <img src=photo.thumb.clone() alt="" loading="lazy" />
                        <span>{caption}</span>
                    </button>
                }
            })
            .collect_view()
    };
    view! {
        <Show when=move || !photos.with(Vec::is_empty)>
            <section class="study-place__section" data-role="place-photos">
                <h3 class="study-place__label">
                    "Fotky" <span class="study-place__count">{move || photos.with(Vec::len)}</span>
                </h3>
                <div class="study-photos">{strip}</div>
            </section>
        </Show>
        {move || open.get().map(|first| view! { <PhotoViewer photos=photos first=first open=open /> })}
    }
}

#[component]
fn PhotoViewer(
    photos: Signal<Vec<ArticlePhoto>>,
    first: usize,
    open: RwSignal<Option<usize>>,
) -> impl IntoView {
    let track = NodeRef::<Div>::new();
    let shown = RwSignal::new(first);
    let total = move || photos.with(Vec::len);
    // Start on the tapped photo (after the track has its width).
    Effect::new(move |_| {
        if let Some(track) = track.get() {
            let width = f64::from(track.client_width());
            track.set_scroll_left((width * first as f64) as i32);
        }
    });
    let figures = move || {
        photos
            .get()
            .into_iter()
            .map(|photo| {
                let credit = match (photo.credit.is_empty(), photo.licence.is_empty()) {
                    (false, false) => format!("Foto: {} · {} · ", photo.credit, photo.licence),
                    (false, true) => format!("Foto: {} · ", photo.credit),
                    _ => String::new(),
                };
                view! {
                    <figure class="study-viewer__figure">
                        <img src=photo.full.clone() alt=photo.caption.clone() loading="lazy" />
                        <figcaption>
                            {photo.caption.clone()}
                            <small data-role="place-photo-credit">
                                {credit}
                                <a
                                    href=photo.page.clone()
                                    target="_blank"
                                    rel="noopener"
                                    data-role="place-photo-source"
                                >
                                    "zdroj"
                                </a>
                            </small>
                        </figcaption>
                    </figure>
                }
            })
            .collect_view()
    };
    view! {
        <div class="study-viewer" data-role="place-photo-viewer" role="dialog" aria-label="Fotky">
            <div class="study-viewer__bar">
                <span data-role="place-photo-count">
                    {move || format!("{} / {}", shown.get() + 1, total())}
                </span>
                <button
                    type="button"
                    class="study-viewer__close"
                    data-role="place-photo-close"
                    aria-label="Zavrieť"
                    on:click=move |_| open.set(None)
                >
                    "\u{2715}"
                </button>
            </div>
            <div class="study-viewer__track" node_ref=track use:follow_swipe=shown>
                {figures}
            </div>
        </div>
    }
}
