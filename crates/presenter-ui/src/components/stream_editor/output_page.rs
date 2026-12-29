//! The output's own page as a picture in the editor.

use leptos::html::Iframe;
use leptos::prelude::*;

/// A new address gets a new frame. A frame that goes elsewhere is a step in the
/// tab's history, and the phone's Back would take that step before it closes
/// what lies over the page.
#[component]
pub(super) fn OutputPage(
    role: &'static str,
    title: &'static str,
    src: Memo<String>,
    #[prop(optional)] frame: NodeRef<Iframe>,
    #[prop(optional, into)] loaded: Option<Callback<()>>,
) -> impl IntoView {
    view! {
        <For each=move || [src.get()] key=String::clone let:src>
            <iframe
                data-role=role
                node_ref=frame
                src=src
                title=title
                tabindex="-1"
                on:load=move |_| {
                    if let Some(loaded) = loaded {
                        loaded.run(());
                    }
                }
            ></iframe>
        </For>
    }
}

/// Without the live nameplate, and not counted among the displays.
pub(super) fn preview_base(slug: &str) -> String {
    format!("/stream/{slug}?preview=1")
}

/// Post `json` into the frame; its page listens to our own origin only.
pub(super) fn post_to_frame(frame: NodeRef<Iframe>, json: &str) {
    let Some(win) = frame.get_untracked().and_then(|of| of.content_window()) else {
        return;
    };
    let origin = leptos::web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .unwrap_or_else(|| "*".to_string());
    let _ = win.post_message(&json.into(), &origin);
}
