//! The large picture. It is the output's own page (`/stream/{slug}?preview=1`,
//! #709), so it is what OBS gets, with the transparent parts seen. With
//! `&scene=<id>` it shows the open scene whether it is on the stream or not
//! (#1071), and every change of the draft is posted into it, so nothing has to
//! be saved to be seen (#777). [`CanvasOverlay`] lies over it and moves things.

use leptos::prelude::*;
use presenter_core::SceneKind;

use super::canvas_overlay::CanvasOverlay;
use super::choice::Choice;
use super::scene_list::NOT_LIVE;
use super::StreamEditorCtx;
use crate::components::icon::{icon, BACK, DOTS};
use crate::components::stream::draft_preview::serialize_message;
use crate::state::tap_shield::TurningKey;

/// The open scene, or what is on the stream: while the operator watches it, and
/// on a computer until a scene is opened.
#[component]
pub fn SceneView(ctx: StreamEditorCtx) -> impl IntoView {
    let open = Memo::new(move |_| ctx.selected_scene.get());
    let is_live = Memo::new(move |_| ctx.watches.get() || open.get().is_none());
    view! {
        <section class="work" data-role="stream-preview">
            <header class="scene-title">
                <button
                    type="button"
                    class="ws-button ws-icon ws-quiet to-lists"
                    data-role="stream-panel-close"
                    aria-label="Späť na scény"
                    on:click=move |_| ctx.leave_scene()
                >
                    {icon(BACK)}
                </button>
                <Show when=move || is_live.get() fallback=move || view! { <OpenScene ctx=ctx /> }>
                    <h1 data-role="stream-preview-title">"Naživo"</h1>
                    <Show
                        when=move || open.get().is_some()
                        fallback=|| view! {
                            <span class="hint">"Klikni na názov scény a tu ju upravíš."</span>
                        }
                    >
                        <button
                            type="button"
                            class="ws-button"
                            data-role="stream-preview-scene"
                            on:click=move |_| ctx.watches.set(false)
                        >
                            {move || format!("Späť na „{}“", name_of(ctx, open.get()))}
                        </button>
                    </Show>
                </Show>
            </header>
            <div class="canvas">
                <Film ctx=ctx is_live=is_live />
            </div>
        </section>
    }
}

fn name_of(ctx: StreamEditorCtx, scene: Option<i64>) -> String {
    scene
        .and_then(|id| ctx.scene(id, |scene| scene.name.clone()))
        .unwrap_or_default()
}

/// The name of the open scene, and what can be done with the whole of it.
#[component]
fn OpenScene(ctx: StreamEditorCtx) -> impl IntoView {
    let id = Memo::new(move |_| ctx.selected_scene.get().unwrap_or_default());
    let kind = Memo::new(move |_| {
        ctx.scene(id.get(), |scene| scene.kind)
            .unwrap_or(SceneKind::Base)
    });
    let owner = Memo::new(move |_| ctx.shared_from(id.get()));
    let is_on = Memo::new(move |_| ctx.is_on(id.get()));
    let turning = TurningKey::new(move || (id.get(), is_on.get()));
    let is_overlay = move || kind.get() == SceneKind::Overlay;
    let key = move || if is_on.get() { "Naživo" } else { "Zobraziť" };
    let title = move || match (ctx.editing_live(), is_on.get(), is_overlay()) {
        (false, _, _) => NOT_LIVE,
        (true, true, true) => "Zložiť zo streamu",
        (true, true, false) => "Je naživo. Zloží ju iná základná scéna alebo „Žiadna“.",
        (true, false, _) => "Pustiť na stream",
    };
    view! {
        <h1 data-role="stream-preview-title">{move || name_of(ctx, Some(id.get()))}</h1>
        <Show when=move || owner.with(Option::is_some)>
            <span class="hint">{move || format!("zdieľaná z {}", owner.get().unwrap_or_default())}</span>
        </Show>
        <button
            type="button"
            class="ws-button puts-live"
            data-role="stream-scene-show"
            aria-pressed=move || is_on.get().to_string()
            title=title
            prop:disabled=move || !ctx.editing_live()
            aria-disabled=move || turning.rests()
            on:click=move |ev| {
                if turning.takes(&ev) {
                    ctx.show_or_hide(id.get_untracked(), kind.get_untracked());
                }
            }
        >
            {key}
        </button>
        <Choice ctx=ctx id="scene" name="Scéna" label=|| icon(DOTS) is_drawing=true>
            <SceneActions ctx=ctx id=id kind=kind owner=owner />
        </Choice>
    }
}

/// #1022: a scene that belongs to another preset can be moved here and taken out
/// of this one; its name and what is on it are changed there.
#[component]
fn SceneActions(
    ctx: StreamEditorCtx,
    id: Memo<i64>,
    kind: Memo<SceneKind>,
    owner: Memo<Option<String>>,
) -> impl IntoView {
    let is_own = move || owner.with(Option::is_none);
    let is_copy = move || {
        ctx.scene(id.get(), |scene| scene.forked_from_scene_id.is_some())
            .unwrap_or(false)
    };
    // Its place among those of its kind, and how many there are.
    let place = move || {
        let ids = ctx.scenes_of(kind.get());
        let at = ids.iter().position(|one| *one == id.get()).unwrap_or(0);
        (at, ids.len())
    };
    view! {
        <Show when=is_own>
            <button
                type="button"
                class="ws-row"
                data-role="stream-scene-rename"
                on:click=move |_| ctx.rename_scene(id.get_untracked())
            >
                <span>"Premenovať…"</span>
            </button>
        </Show>
        <button
            type="button"
            class="ws-row"
            data-role="stream-scene-up"
            prop:disabled=move || place().0 == 0
            on:click=move |_| ctx.move_scene(id.get_untracked(), true)
        >
            <span>"Posunúť vyššie"</span>
        </button>
        <button
            type="button"
            class="ws-row"
            data-role="stream-scene-down"
            prop:disabled=move || { let (at, count) = place(); at + 1 >= count }
            on:click=move |_| ctx.move_scene(id.get_untracked(), false)
        >
            <span>"Posunúť nižšie"</span>
        </button>
        <Show when=is_copy>
            <button
                type="button"
                class="ws-row"
                data-role="stream-scene-reshare"
                title="Vlastná kópia sa zahodí a scéna bude zas tá zdieľaná"
                on:click=move |_| ctx.reshare_scene(id.get_untracked())
            >
                <span>"Znova zdieľať…"</span>
            </button>
        </Show>
        <Show
            when=is_own
            fallback=move || view! {
                <button
                    type="button"
                    class="ws-row is-bad"
                    data-role="stream-scene-unlink"
                    on:click=move |_| ctx.unlink_scene(id.get_untracked())
                >
                    <span>"Odobrať z predvoľby…"</span>
                </button>
            }
        >
            <button
                type="button"
                class="ws-row is-bad"
                data-role="stream-scene-delete"
                on:click=move |_| ctx.delete_scene(id.get_untracked())
            >
                <span>"Zmazať scénu…"</span>
            </button>
        </Show>
    }
}

/// The picture itself, 16:9.
#[component]
fn Film(ctx: StreamEditorCtx, is_live: Memo<bool>) -> impl IntoView {
    let frame = NodeRef::<leptos::html::Iframe>::new();
    // A memo: reading the def again must not load the page again.
    let src = Memo::new(move |_| {
        let base = ctx.output_slug.with(|slug| preview_base(slug));
        match ctx.selected_scene.get() {
            Some(id) if !is_live.get() => format!("{base}&scene={id}"),
            _ => base,
        }
    });
    // What is on the stream is shown as it is stored: no draft leaks into it.
    let message = move || {
        let id = ctx.selected_element.get().filter(|_| !is_live.get());
        serialize_message(id, id.map(|_| ctx.draft.get()))
    };
    Effect::new(move |_| push_draft(frame, message()));
    // Somebody else's scene is only looked at.
    let is_edited = Memo::new(move |_| {
        let own = |id| ctx.scene(id, |scene| scene.shared_from.is_none());
        !is_live.get() && ctx.selected_scene.get().and_then(own) == Some(true)
    });
    view! {
        <div class="film" data-edited=move || is_edited.get().to_string()>
            <iframe
                data-role="stream-preview-frame"
                node_ref=frame
                src=move || src.get()
                title="Obraz scény"
                // A page that was loaded anew has heard nothing yet.
                on:load=move |_| push_draft(frame, untrack(message))
            ></iframe>
            <Show when=move || is_edited.get()>
                <CanvasOverlay ctx=ctx />
            </Show>
        </div>
    }
}

/// The output's own page as a preview: no live nameplate, no count of it among
/// the displays.
pub(super) fn preview_base(slug: &str) -> String {
    format!("/stream/{slug}?preview=1")
}

/// Post `json` into a preview; its page listens to our own origin only.
pub(super) fn post_to_frame(iframe: &leptos::web_sys::HtmlIFrameElement, json: &str) {
    let Some(win) = iframe.content_window() else {
        return;
    };
    let origin = leptos::web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .unwrap_or_else(|| "*".to_string());
    let _ = win.post_message(&json.into(), &origin);
}

fn push_draft(frame: NodeRef<leptos::html::Iframe>, json: String) {
    if let Some(iframe) = frame.get_untracked() {
        post_to_frame(&iframe, &json);
    }
}
