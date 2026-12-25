//! The embedded player of a place's video (#1089), with Slovak captions of
//! YouTube's own translation switched on by themselves (#1118). No Google
//! script enters the page: the player is spoken to over `postMessage`
//! (`state/study_video.rs` knows the words). A failure here leaves the video
//! playing as it is.

use leptos::html::Iframe;
use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::state::session;
use crate::state::study::TextSize;
use crate::state::study_video::{
    caption_size, first_caption_size, listening, player_src, SlovakCaptions, PLAYER_ORIGIN,
};

/// The reader's own size of the captions, per device.
const KEY_CAPTION_SIZE: &str = "study.captionSize";

/// How often and how many times the page asks a loaded player to talk.
const ASK_EVERY_MS: u32 = 1_000;
const ASK_TIMES: u32 = 5;

/// `to` = the origin that may read it.
fn say(frame: &web_sys::HtmlIFrameElement, message: &str, to: &str) {
    if let Some(player) = frame.content_window() {
        if let Err(err) = player.post_message(&JsValue::from_str(message), to) {
            log::info!("video captions: the player was not reached: {err:?}");
        }
    }
}

/// A message counts only from the player's own origin and frame.
fn from_player(ev: &web_sys::MessageEvent, frame: &web_sys::HtmlIFrameElement) -> bool {
    ev.origin() == PLAYER_ORIGIN
        && match (ev.source(), frame.content_window()) {
            (Some(source), Some(player)) => js_sys::Object::is(source.as_ref(), player.as_ref()),
            _ => false,
        }
}

/// Listen to the player as long as it is shown and send what its messages
/// call for; `heard` says that it answers, `ready` that it takes a size.
fn hear_player(
    frame: NodeRef<Iframe>,
    heard: RwSignal<bool>,
    ready: RwSignal<bool>,
    size: RwSignal<TextSize>,
) {
    let window = crate::utils::window::window();
    let captions = StoredValue::new(SlovakCaptions::default());
    let handler =
        Closure::<dyn Fn(web_sys::MessageEvent)>::new(move |ev: web_sys::MessageEvent| {
            let Some(frame) = frame.try_get_untracked().flatten() else {
                return;
            };
            if !from_player(&ev, &frame) {
                return;
            }
            let Some(message) = ev.data().as_string() else {
                return;
            };
            if !heard.get_untracked() {
                heard.set(true);
            }
            let Some((commands, asked)) = captions.try_update_value(|player| {
                let commands = player.hear(&message);
                (commands, player.asked())
            }) else {
                return;
            };
            if asked && !ready.get_untracked() {
                ready.set(true);
                say(&frame, &caption_size(size.get_untracked()), PLAYER_ORIGIN);
            }
            for command in commands {
                say(&frame, &command, PLAYER_ORIGIN);
            }
        });
    if window
        .add_event_listener_with_callback("message", handler.as_ref().unchecked_ref())
        .is_err()
    {
        return;
    }
    let held = StoredValue::new_local(Some((window, handler)));
    on_cleanup(move || {
        if let Some((window, handler)) = held.try_update_value(Option::take).flatten() {
            let _ = window
                .remove_event_listener_with_callback("message", handler.as_ref().unchecked_ref());
        }
    });
}

fn first_size() -> TextSize {
    let window = crate::utils::window::window();
    let side = |px: Result<JsValue, JsValue>| px.ok().and_then(|px| px.as_f64());
    let sides = (
        side(window.inner_width()).unwrap_or(f64::MAX),
        side(window.inner_height()).unwrap_or(f64::MAX),
    );
    first_caption_size(session::get_persistent(KEY_CAPTION_SIZE).as_deref(), sides)
}

#[component]
pub(super) fn VideoPlayer(
    id: String,
    #[prop(into)] title: Signal<String>,
    close: Callback<()>,
) -> impl IntoView {
    let frame = NodeRef::<Iframe>::new();
    let heard = RwSignal::new(false);
    let ready = RwSignal::new(false);
    let size = RwSignal::new(first_size());
    hear_player(frame, heard, ready, size);
    let set_size = move |to: Option<TextSize>| {
        let Some(to) = to else { return };
        session::set_persistent(KEY_CAPTION_SIZE, to.key());
        size.set(to);
        // Before the player is ready it gets the size with its first commands.
        if let (true, Some(frame)) = (ready.get_untracked(), frame.get_untracked()) {
            say(&frame, &caption_size(to), PLAYER_ORIGIN);
        }
    };
    let smaller = move || size.get().smaller();
    let larger = move || size.get().larger();
    // To any origin: when YouTube cannot be reached the frame holds the
    // browser's own error page, and a message meant for another origin would
    // be a red line in the console. It says nothing but "talk to me".
    let loaded = move |_| {
        leptos::task::spawn_local(async move {
            for _ in 0..ASK_TIMES {
                let (Some(false), Some(Some(frame))) =
                    (heard.try_get_untracked(), frame.try_get_untracked())
                else {
                    return;
                };
                say(&frame, &listening(), "*");
                gloo_timers::future::TimeoutFuture::new(ASK_EVERY_MS).await;
            }
        });
    };
    let origin = crate::utils::window::window()
        .location()
        .origin()
        .unwrap_or_default();
    view! {
        <iframe
            node_ref=frame
            data-role="place-video-frame"
            src=player_src(&id, &origin)
            title=move || title.get()
            allow="autoplay; encrypted-media; picture-in-picture"
            allowfullscreen=true
            on:load=loaded
        ></iframe>
        <div class="study-player-bar">
            <button
                type="button"
                class="study-button"
                data-role="place-video-text-smaller"
                aria-label="Menšie titulky"
                disabled=move || smaller().is_none()
                on:click=move |_| set_size(smaller())
            >
                "A\u{2212}"
            </button>
            <button
                type="button"
                class="study-button"
                data-role="place-video-text-larger"
                aria-label="Väčšie titulky"
                disabled=move || larger().is_none()
                on:click=move |_| set_size(larger())
            >
                "A+"
            </button>
            <button
                type="button"
                class="study-button"
                data-role="place-video-close"
                on:click=move |_| close.run(())
            >
                "Zavrieť"
            </button>
        </div>
    }
}
