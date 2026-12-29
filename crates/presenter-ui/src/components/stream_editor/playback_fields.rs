//! The photographs and videos of a Google Drive folder (#843): the link, how
//! long a photograph stays, the sound, and how far the copying of the folder is;
//! and the music under them (#1185), a folder of its own with a volume.
//!
//! The state is that of the link in the draft. It is asked for again while it can
//! still change by itself (the worker copies, or has not begun), every 2 s at
//! first and every 15 s later, and after every change of the output, because
//! „Uložiť“ starts the copying. „Obnoviť“ starts it at once, also before that.

use chrono::{DateTime, Local, Utc};
use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use presenter_api::stream::files::{AnyFolder, Folder, ReadPlayback, RefreshPlayback};
use presenter_core::{
    parse_drive_folder_url, PlaybackPlaylist, StreamElementProps,
    STREAM_PLAYBACK_IMAGE_SECONDS_MAX, STREAM_PLAYBACK_IMAGE_SECONDS_MIN,
};

use super::element_form::{Fit, Opacity};
use super::fields::{
    from_percent, held, to_percent, value, Number, Part, Range, Tick, Value, PERCENT,
};
use super::playback_status::{link_problem, poll_delay_ms, should_poll, status_line, Wants};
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

#[component]
pub fn PlaybackFields(ctx: StreamEditorCtx) -> impl IntoView {
    use StreamElementProps::Playback;
    const SECONDS: Range = held(
        STREAM_PLAYBACK_IMAGE_SECONDS_MIN as f32,
        STREAM_PLAYBACK_IMAGE_SECONDS_MAX as f32,
        1.0,
    );
    let draft = ctx.draft;
    let link = value(
        draft,
        |props| match props {
            Playback { source_url, .. } => source_url.clone(),
            _ => String::new(),
        },
        |props, new| {
            if let Playback { source_url, .. } = props {
                *source_url = new;
            }
        },
    );
    let seconds = value(
        draft,
        |props| match props {
            Playback { image_seconds, .. } => Some(*image_seconds as f32),
            _ => None,
        },
        |props, new: Option<f32>| {
            if let (Playback { image_seconds, .. }, Some(new)) = (props, new) {
                *image_seconds = new as u32;
            }
        },
    );
    let muted = value(
        draft,
        |props| matches!(props, Playback { muted: true, .. }),
        |props, on| {
            if let Playback { muted, .. } = props {
                *muted = on;
            }
        },
    );
    view! {
        <Part name="Fotky a videá" role="stream-playback-fields">
            <FolderLink ctx=ctx link=link wants=Wants::Pictures roles=&PICTURES>
                "Priečinok zdieľaj ako „ktokoľvek s odkazom“. Fotky a videá (MP4, WebM) sa hrajú v poradí ako na Drive, dookola."
            </FolderLink>
            <div class="fields">
                <Number label="Fotka na (s)" role="stream-playback-seconds" value=seconds range=SECONDS class="wide" />
                <Opacity draft=draft role="stream-playback-opacity" />
                <Fit draft=draft role="stream-playback-fit" />
            </div>
            <div class="ticks">
                <Tick label="Videá bez zvuku" role="stream-playback-muted" value=muted />
            </div>
        </Part>
        <MusicFields ctx=ctx />
    }
}

/// The music under the photographs.
#[component]
fn MusicFields(ctx: StreamEditorCtx) -> impl IntoView {
    use StreamElementProps::Playback;
    let link = value(
        ctx.draft,
        |props| match props {
            Playback { music, .. } => music.source_url.clone(),
            _ => String::new(),
        },
        |props, new| {
            if let Playback { music, .. } = props {
                music.source_url = new;
            }
        },
    );
    let volume = value(
        ctx.draft,
        |props| match props {
            Playback { music, .. } => Some(to_percent(music.volume)),
            _ => None,
        },
        |props, new: Option<f32>| {
            if let (Playback { music, .. }, Some(new)) = (props, new) {
                music.volume = from_percent(new);
            }
        },
    );
    let has_link = Memo::new(move |_| link.now.with(|link| !link.trim().is_empty()));
    view! {
        <Part name="Hudba" role="stream-music-fields">
            <FolderLink ctx=ctx link=link wants=Wants::Songs roles=&SONGS>
                "Skladby (MP3, M4A, OGG, WAV, FLAC) hrajú dookola a výmena fotky ich nepreruší. V ukážke ich nepočuť, len na výstupe."
            </FolderLink>
            <Show when=move || has_link.get()>
                <div class="fields">
                    <Number label="Hlasitosť v %" role="stream-music-volume" value=volume range=PERCENT class="wide" />
                </div>
            </Show>
        </Part>
    }
}

/// How the controls of a folder's link are called in the page.
struct Roles {
    link: &'static str,
    problem: &'static str,
    status: &'static str,
    refresh: &'static str,
}

const PICTURES: Roles = Roles {
    link: "stream-playback-link",
    problem: "stream-playback-link-error",
    status: "stream-playback-status",
    refresh: "stream-playback-refresh",
};
const SONGS: Roles = Roles {
    link: "stream-music-link",
    problem: "stream-music-link-error",
    status: "stream-music-status",
    refresh: "stream-music-refresh",
};

/// The link to a folder of Google Drive: what is wrong with it, what the folder
/// is for, and how far its copying is.
#[component]
fn FolderLink(
    ctx: StreamEditorCtx,
    link: Value<String>,
    wants: Wants,
    roles: &'static Roles,
    children: Children,
) -> impl IntoView {
    let problem = move || link.now.with(|link| link_problem(link));
    view! {
        <label class="ws-named">
            <span>"Odkaz na priečinok Google Drive"</span>
            <input
                type="url"
                class="ws-field"
                data-role=roles.link
                placeholder="https://drive.google.com/drive/folders/…"
                prop:value=move || link.now.get()
                on:input=move |ev| link.set.run(event_target_value(&ev))
            />
        </label>
        <Show when=move || problem().is_some()>
            <p class="refused" data-role=roles.problem>
                {move || problem().unwrap_or_default()}
            </p>
        </Show>
        <p class="hint">{children()}</p>
        <FolderState ctx=ctx link=link.now wants=wants roles=roles />
    }
}

/// How far the copying of the folder is, and the key that starts it.
#[component]
fn FolderState(
    ctx: StreamEditorCtx,
    link: Memo<String>,
    wants: Wants,
    roles: &'static Roles,
) -> impl IntoView {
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
        playlist.with(|p| status_line(wants, p.as_ref(), local_hhmm))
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
                Err(err) => ctx.talk.bad(format!("Obnovenie zlyhalo: {err}")),
            }
        });
    };
    view! {
        <Show when=move || link.with(|link| is_folder(link))>
            <div class="folder-state">
                <span data-role=roles.status data-state=move || line().state>
                    {move || line().text}
                </span>
                <button
                    type="button"
                    class="ws-button"
                    data-role=roles.refresh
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
