//! The place sheet's photos (#1089): a strip of large thumbnails and an
//! in-app full-screen viewer (one finger swipes = scroll-snap, pinch-zoom,
//! arrows and keys on a computer, caption, author, licence, one small "zdroj"
//! link). A photo never opens the Wikimedia page (owner 17.12.2026: "obrázok
//! ktorý keď otvorím tak čistý bordel").

use crate::components::icon::{self, icon};
use leptos::html::Div;
use leptos::prelude::*;
use presenter_core::bible::place_story::ArticlePhoto;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use super::place_texts::SlovakTexts;

/// The photo the track stands on.
fn position(track: &web_sys::Element) -> usize {
    let width = f64::from(track.client_width().max(1));
    (f64::from(track.scroll_left()) / width).round().max(0.0) as usize
}

fn go_to(track: &web_sys::Element, at: usize) {
    track.set_scroll_left(track.client_width() * i32::try_from(at).unwrap_or(0));
}

/// What a photo is called where only a name fits.
fn photo_name(at: usize, photo: &ArticlePhoto, texts: SlovakTexts) -> String {
    texts
        .caption(&photo.caption)
        .unwrap_or_else(|| format!("Fotka {}", at + 1))
}

/// ← → and Esc belong to the open viewer: caught on the way down, so the
/// page's own keys (a verse back / on) never see them.
fn install_keys(step: impl Fn(isize) + 'static, open: RwSignal<Option<usize>>) {
    let window = crate::utils::window::window();
    let handler =
        Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
            if ev.ctrl_key() || ev.meta_key() || ev.alt_key() {
                return;
            }
            match ev.key().as_str() {
                "ArrowLeft" => step(-1),
                "ArrowRight" => step(1),
                "Escape" => open.set(None),
                _ => return,
            }
            ev.prevent_default();
            ev.stop_propagation();
        });
    if window
        .add_event_listener_with_callback_and_bool(
            "keydown",
            handler.as_ref().unchecked_ref(),
            true,
        )
        .is_err()
    {
        return;
    }
    let held = StoredValue::new_local(Some((window, handler)));
    on_cleanup(move || {
        if let Some((window, handler)) = held.try_update_value(Option::take).flatten() {
            let _ = window.remove_event_listener_with_callback_and_bool(
                "keydown",
                handler.as_ref().unchecked_ref(),
                true,
            );
        }
    });
}

/// The viewer has the focus while it is open (or Enter would press the clicked
/// thumbnail behind it again); then it goes back to where it was.
fn hold_focus(viewer: NodeRef<Div>) {
    let before = document()
        .active_element()
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok());
    let before = StoredValue::new_local(before);
    Effect::new(move |_| {
        if let Some(viewer) = viewer.get() {
            let _ = viewer.focus();
        }
    });
    on_cleanup(move || {
        if let Some(element) = before.try_update_value(Option::take).flatten() {
            let _ = element.focus();
        }
    });
}

/// The shown photo follows the swipe: its own listener, removed when the
/// viewer goes (no `on:scroll`: Leptos leaves its listener on the element,
/// and a queued scroll would call a dropped closure, `bible-study.md`).
fn follow_swipe(el: web_sys::Element, shown: RwSignal<usize>) {
    let track = el.clone();
    let handler = Closure::<dyn Fn()>::new(move || {
        let _ = shown.try_set(position(&track));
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
pub(super) fn PhotoStrip(
    #[prop(into)] photos: Signal<Vec<ArticlePhoto>>,
    texts: SlovakTexts,
) -> impl IntoView {
    let open = RwSignal::new(None::<usize>);
    let strip = move || {
        photos
            .get()
            .into_iter()
            .enumerate()
            .map(|(at, photo)| {
                let thumb = photo.thumb.clone();
                view! {
                    <button
                        type="button"
                        class="study-photos__item"
                        data-role="place-photo"
                        aria-label=move || photo_name(at, &photo, texts)
                        on:click=move |_| open.set(Some(at))
                    >
                        <img src=thumb alt="" loading="lazy" />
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
        {move || open.get().map(|first| view! { <PhotoViewer photos=photos texts=texts first=first open=open /> })}
    }
}

#[component]
fn PhotoViewer(
    photos: Signal<Vec<ArticlePhoto>>,
    texts: SlovakTexts,
    first: usize,
    open: RwSignal<Option<usize>>,
) -> impl IntoView {
    let track = NodeRef::<Div>::new();
    let shown = RwSignal::new(first);
    let total = move || photos.with(Vec::len);
    let is_last = move || shown.get() + 1 >= total();
    // Start on the tapped photo (after the track has its width).
    Effect::new(move |_| {
        if let Some(track) = track.get() {
            go_to(&track, first);
        }
    });
    // From where the track stands, never from `shown`: its scroll event comes
    // later, and two quick presses must move two photos.
    let step = move |by: isize| {
        if let Some(track) = track.get_untracked() {
            let last = photos.with_untracked(Vec::len).saturating_sub(1);
            go_to(&track, position(&track).saturating_add_signed(by).min(last));
        }
    };
    install_keys(step, open);
    let viewer = NodeRef::<Div>::new();
    hold_focus(viewer);
    let figures = move || {
        photos
            .get()
            .into_iter()
            .enumerate()
            .map(|(at, photo)| {
                let said = photo.caption.clone();
                let caption = move || {
                    texts.caption(&said).map(|text| {
                        view! { <span class="study-viewer__caption" data-role="place-photo-caption">{text}</span> }
                    })
                };
                let credit = match (photo.credit.is_empty(), photo.licence.is_empty()) {
                    (false, false) => format!("Foto: {} · {} · ", photo.credit, photo.licence),
                    (false, true) => format!("Foto: {} · ", photo.credit),
                    _ => String::new(),
                };
                let (full, page) = (photo.full.clone(), photo.page.clone());
                view! {
                    <figure class="study-viewer__figure">
                        <img src=full alt=move || photo_name(at, &photo, texts) loading="lazy" />
                        <figcaption>
                            {caption}
                            <small data-role="place-photo-credit">
                                {credit}
                                <a
                                    href=page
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
        <div
            class="study-viewer"
            data-role="place-photo-viewer"
            role="dialog"
            aria-modal="true"
            aria-label="Fotky"
            tabindex="-1"
            node_ref=viewer
        >
            <div class="study-viewer__bar">
                <span data-role="place-photo-count">
                    {move || format!("{} / {}", shown.get() + 1, total())}
                </span>
                <button
                    type="button"
                    class="ws-button ws-icon"
                    data-role="place-photo-close"
                    aria-label="Zavrieť"
                    on:click=move |_| open.set(None)
                >
                    {icon(icon::CROSS)}
                </button>
            </div>
            <div class="study-viewer__track" node_ref=track use:follow_swipe=shown>
                {figures}
            </div>
            <button
                type="button"
                class="ws-button ws-icon study-viewer__arrow study-viewer__arrow--prev"
                data-role="place-photo-prev"
                aria-label="Predchádzajúca fotka"
                hidden=move || shown.get() == 0
                on:click=move |_| step(-1)
            >
                {icon(icon::BACK)}
            </button>
            <button
                type="button"
                class="ws-button ws-icon study-viewer__arrow study-viewer__arrow--next"
                data-role="place-photo-next"
                aria-label="Ďalšia fotka"
                hidden=is_last
                on:click=move |_| step(1)
            >
                {icon(icon::FORWARD)}
            </button>
        </div>
    }
}
