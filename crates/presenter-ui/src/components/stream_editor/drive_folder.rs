//! The files of a Google Drive folder (#843): its link, and how far the copying of
//! the folder is.
//!
//! The state is that of the link in the draft. It is asked for again while it can
//! still change by itself (the worker copies, or has not begun), every 2 s at
//! first and every 15 s later, and after every change of the output, because
//! „Uložiť“ starts the copying. „Obnoviť“ starts it at once, also before that.

use chrono::{DateTime, Local, Utc};
use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use presenter_api::stream::files::{AnyFolder, Folder, ReadPlayback, RefreshPlayback};
use presenter_core::{parse_drive_folder_url, PlaybackPart, PlaybackPlaylist};

use super::fields::Value;
use super::playback_fields::role_of;
use super::playback_status::{link_problem, poll_delay_ms, should_poll, status_line};
use super::StreamEditorCtx;
use crate::api::call::call;

/// The state of the folder; `Copy` for what answers later.
#[derive(Clone, Copy)]
struct StatusState {
    playlist: RwSignal<Option<PlaybackPlaylist>>,
    /// Counts the requests: the answer to an older one is dropped.
    request: StoredValue<u64>,
}

fn local_hhmm(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local).format("%H:%M").to_string()
}

/// The link to a folder of Google Drive: what is wrong with it, what the folder
/// is for, and how far its copying is.
#[component]
pub fn FolderLink(
    ctx: StreamEditorCtx,
    link: Value<String>,
    part: PlaybackPart,
    children: Children,
) -> impl IntoView {
    let problem = move || link.now.with(|link| link_problem(link));
    view! {
        <label class="ws-named">
            <span>"Odkaz na priečinok Google Drive"</span>
            <input
                type="url"
                class="ws-field"
                data-role=role_of(part, "link")
                placeholder="https://drive.google.com/drive/folders/…"
                prop:value=move || link.now.get()
                on:input=move |ev| link.set.run(event_target_value(&ev))
            />
        </label>
        <Show when=move || problem().is_some()>
            <p class="refused" data-role=role_of(part, "link-error")>
                {move || problem().unwrap_or_default()}
            </p>
        </Show>
        <p class="hint">{children()}</p>
        <FolderState ctx=ctx link=link.now part=part />
    }
}

/// How far the copying of the folder is, and the key that starts it.
#[component]
fn FolderState(ctx: StreamEditorCtx, link: Memo<String>, part: PlaybackPart) -> impl IntoView {
    let is_folder = |link: &str| parse_drive_folder_url(link).is_ok();
    let status = StatusState {
        playlist: RwSignal::new(None),
        request: StoredValue::new(0),
    };
    let revision = Memo::new(move |_| {
        ctx.def
            .with(|def| def.as_ref().map(|def| def.config_revision))
    });
    // A new link forgets the old state; after a change of the output it stays on
    // the screen until the new one came.
    Effect::new(move |previous: Option<String>| {
        let url = link.get();
        revision.get();
        if previous.as_deref() != Some(url.as_str()) {
            status.playlist.set(None);
        }
        if is_folder(&url) {
            load_status(status, url.clone(), 0);
        } else {
            // What is on its way is about the link before.
            status.request.update_value(|r| *r += 1);
        }
        url
    });
    let line = move || {
        let playlist = status.playlist;
        playlist.with(|p| status_line(part, p.as_ref(), local_hhmm))
    };
    let is_asking = RwSignal::new(false);
    let on_refresh = move |_| {
        let url = link.get_untracked();
        if !is_folder(&url) || is_asking.get_untracked() {
            return;
        }
        is_asking.set(true);
        leptos::task::spawn_local(async move {
            let folder = AnyFolder {
                url: Some(url.clone()),
            };
            let result = call(RefreshPlayback, (), folder).await;
            let _ = is_asking.try_set(false);
            match result {
                Ok(()) => load_status(status, url, 0),
                Err(err) => ctx.talk.failed("Obnovenie zlyhalo", &err),
            }
        });
    };
    view! {
        <Show when=move || link.with(|link| is_folder(link))>
            <div class="folder-state">
                <span data-role=role_of(part, "status") data-state=move || line().state>
                    {move || line().text}
                </span>
                <button
                    type="button"
                    class="ws-button"
                    data-role=role_of(part, "refresh")
                    prop:disabled=move || is_asking.get()
                    on:click=on_refresh
                >
                    "Obnoviť"
                </button>
            </div>
        </Show>
    }
}

/// Ask for the state of `url`, and again while it can still change by itself.
fn load_status(status: StatusState, url: String, polls: u32) {
    let Some(request) = status.request.try_update_value(|r| {
        *r += 1;
        *r
    }) else {
        return;
    };
    leptos::task::spawn_local(async move {
        let result = call(ReadPlayback, (), Folder { url: url.clone() }).await;
        if status.request.try_get_value() != Some(request) {
            return;
        }
        let playlist = match result {
            Ok(playlist) => playlist,
            Err(err) => {
                leptos::logging::log!("stream editor: playback status failed: {err:?}");
                return;
            }
        };
        let poll = should_poll(&playlist, polls);
        let _ = status.playlist.try_set(Some(playlist));
        if poll {
            // Not when the form is gone, or somebody asked anew.
            Timeout::new(poll_delay_ms(polls), move || {
                if status.request.try_get_value() == Some(request) {
                    load_status(status, url, polls.saturating_add(1));
                }
            })
            .forget();
        }
    });
}
