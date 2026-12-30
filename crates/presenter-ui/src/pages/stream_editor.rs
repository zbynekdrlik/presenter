//! `/ui/stream`: where the graphics of the stream are made and put on it.
//!
//! What the server tells is taken from the line: another person's scene that goes
//! on shows here at once, and a changed look is read again. The parts of the page
//! are in `components/stream_editor`.

use leptos::prelude::*;
use presenter_core::{LiveEvent, StreamShowState};

use crate::components::new_version::NewVersion;
use crate::components::stream_editor::areas::{Area, AreaKeys, AreaPanel};
use crate::components::stream_editor::bar::EditorBar;
use crate::components::stream_editor::element_list::ElementPanel;
use crate::components::stream_editor::fonts::FontPanel;
use crate::components::stream_editor::image_picker::ImagePicker;
use crate::components::stream_editor::on_air::OnAir;
use crate::components::stream_editor::output_dialog::OutputDialog;
use crate::components::stream_editor::plates::NameplatePanel;
use crate::components::stream_editor::scene_list::SceneLists;
use crate::components::stream_editor::scene_view::SceneView;
use crate::components::stream_editor::{lies_over, StreamEditorCtx};
use crate::components::talk::{Talk, TalkParts};
use crate::live;
use crate::state::on_now::OnNow;
use crate::state::phone_shell::install_phone_shell;
use crate::state::saves::run::again;
use crate::utils::file_drop::brings_files;

#[component]
pub fn StreamEditorPage() -> impl IntoView {
    if let Some(body) = crate::utils::window::document_body() {
        let _ = body.set_attribute("class", "framed");
    }
    let on_now = OnNow::new();
    let talk = Talk::default();
    provide_context(talk);
    let ctx = StreamEditorCtx::new(on_now, talk);
    install_phone_shell(ctx.phone);
    ctx.load_all();
    ctx.reload_fonts();
    follow_the_line(ctx, on_now);
    lies_over::install(ctx);
    ask_before_values_go(ctx);
    keep_the_page_from_files();

    let version = RwSignal::new(String::new());
    let is_scene_open = move || ctx.area.get() == Area::Scenes && ctx.scene_is_over();
    // The preset whose scenes are shown: the page is settled when it is the
    // chosen one.
    let shown_preset = move || {
        ctx.def.with(|def| {
            let preset = def.as_ref().and_then(|def| def.preset_id);
            preset.map(|id| id.to_string())
        })
    };
    view! {
        <NewVersion label=version />
        <div
            class="editor"
            data-role="stream-editor-page"
            data-open=move || is_scene_open().then_some("scene")
        >
            <EditorBar ctx=ctx version=version />
            <AreaPanel ctx=ctx area=Area::Scenes class="area-scenes">
                <div class="side" data-role="stream-editor" data-preset-id=shown_preset>
                    <div class="lists"><SceneLists ctx=ctx /></div>
                    <OnAir ctx=ctx />
                </div>
                <SceneView ctx=ctx />
                <ElementPanel ctx=ctx />
            </AreaPanel>
            <AreaPanel ctx=ctx area=Area::Nameplates class="area-plates">
                <NameplatePanel ctx=ctx />
            </AreaPanel>
            <AreaPanel ctx=ctx area=Area::Fonts class="area-fonts">
                <FontPanel ctx=ctx />
            </AreaPanel>
            <Show when=move || ctx.phone.get()>
                <AreaKeys ctx=ctx at_bottom=true />
            </Show>
        </div>
        <OutputDialog ctx=ctx />
        <ImagePicker ctx=ctx />
        <TalkParts />
    }
}

/// Values that nobody saved go with the page, also from an area in which they are
/// not seen: the browser asks before that.
fn ask_before_values_go(ctx: StreamEditorCtx) {
    let asks = window_event_listener(leptos::ev::beforeunload, move |event| {
        if untrack(|| ctx.draft_has_work()) {
            event.prevent_default();
        }
    });
    on_cleanup(move || asks.remove());
}

/// A file that is let go beside the place for files would open in the page's stead.
fn keep_the_page_from_files() {
    let over = window_event_listener(leptos::ev::dragover, |ev| {
        if brings_files(&ev) && !ev.default_prevented() {
            ev.prevent_default();
            if let Some(brought) = ev.data_transfer() {
                brought.set_drop_effect("none");
            }
        }
    });
    let dropped = window_event_listener(leptos::ev::drop, |ev| {
        if brings_files(&ev) {
            ev.prevent_default();
        }
    });
    on_cleanup(move || {
        over.remove();
        dropped.remove();
    });
}

fn follow_the_line(ctx: StreamEditorCtx, on_now: OnNow) {
    let line = live::events("stream", move |event| {
        on_now.take(&event);
        let is_edited = |output: &str| ctx.output_slug.with_untracked(|slug| slug == output);
        match event {
            // #1022: it is about the preset on the stream; another one that is
            // edited shows what it remembers.
            LiveEvent::StreamState {
                output,
                active_scene_id,
                active_overlay_ids,
                config_revision,
            } if is_edited(&output) && ctx.editing_live_untracked() => {
                ctx.active.set(StreamShowState {
                    active_scene_id,
                    active_overlay_ids,
                    config_revision,
                });
            }
            LiveEvent::StreamConfigChanged {
                output,
                config_revision,
            } => {
                // #842: outputs are made and renamed in any editor.
                ctx.reload_outputs();
                // #1022: a change in a preset that is not on the stream does not
                // raise the revision, or the pages in OBS would load again.
                let current = ctx
                    .def
                    .with_untracked(|def| def.as_ref().map_or(0, |def| def.config_revision));
                let is_newer = config_revision > current || !ctx.editing_live_untracked();
                if is_edited(&output) && is_newer {
                    ctx.refresh();
                }
            }
            LiveEvent::StreamPresetsChanged { .. } => ctx.reload_presets(),
            LiveEvent::StreamNameplatesChanged { output } if is_edited(&output) => {
                ctx.plates.reload_list();
            }
            _ => {}
        }
    });
    // Nobody told of a change of the lists while there was no line.
    let connects = line.connects();
    Effect::new(move |_| {
        if connects.get() > 1 {
            ctx.load_all();
            again(ctx.plates, "the server is back");
        }
    });
}
