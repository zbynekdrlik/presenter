//! What a Playback element plays (#843): its photographs and videos, how long a
//! photograph stays and the sound of the videos; and the music under them (#1185),
//! with files and a volume of its own. The files are uploaded (#1202) or those of a
//! Google Drive folder.

use leptos::prelude::*;
use presenter_core::{
    PlaybackPart, PlaybackSource, StreamElementProps, STREAM_PLAYBACK_IMAGE_SECONDS_MAX,
    STREAM_PLAYBACK_IMAGE_SECONDS_MIN,
};

use super::drive_folder::FolderLink;
use super::element_form::{Fit, Opacity};
use super::fields::{
    from_percent, held, to_percent, value, Number, One, OneOf, Part, Range, Tick, PERCENT,
};
use super::props_access::{playback_files, playback_files_mut};
use super::uploaded_files::{Progress, UploadedFiles, Uploads};
use super::StreamEditorCtx;

/// How a control of this part is called in the page.
pub fn role_of(part: PlaybackPart, control: &str) -> String {
    let part = match part {
        PlaybackPart::Pictures => "playback",
        PlaybackPart::Songs => "music",
    };
    format!("stream-{part}-{control}")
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
            <Files ctx=ctx part=PlaybackPart::Pictures />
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
    let is_heard = Memo::new(move |_| {
        ctx.draft.with(|props| {
            let files = playback_files(props, PlaybackPart::Songs);
            files.is_some_and(|files| match files.source {
                PlaybackSource::Drive => !files.source_url.trim().is_empty(),
                PlaybackSource::Uploaded => !files.uploaded.is_empty(),
            })
        })
    });
    view! {
        <Part name="Hudba" role="stream-music-fields">
            <Files ctx=ctx part=PlaybackPart::Songs />
            <Show when=move || is_heard.get()>
                <div class="fields">
                    <Number label="Hlasitosť v %" role="stream-music-volume" value=volume range=PERCENT class="wide" />
                </div>
            </Show>
        </Part>
    }
}

const SOURCES: [PlaybackSource; 2] = [PlaybackSource::Uploaded, PlaybackSource::Drive];

/// Where the files of this part come from, and which they are. The files of the
/// other source stay in the element for the way back.
#[component]
fn Files(ctx: StreamEditorCtx, part: PlaybackPart) -> impl IntoView {
    let draft = ctx.draft;
    let source = value(
        draft,
        move |props| {
            let files = playback_files(props, part);
            let chosen = files.map_or(PlaybackSource::Uploaded, |files| files.source);
            SOURCES.iter().position(|one| *one == chosen).unwrap_or(0)
        },
        move |props, new: usize| {
            if let (Some(files), Some(source)) = (playback_files_mut(props, part), SOURCES.get(new))
            {
                files.source = *source;
            }
        },
    );
    let link = value(
        draft,
        move |props| {
            playback_files(props, part).map_or(String::new(), |files| files.source_url.clone())
        },
        move |props, new| {
            if let Some(files) = playback_files_mut(props, part) {
                files.source_url = new;
            }
        },
    );
    let uploaded = value(
        draft,
        move |props| playback_files(props, part).map_or(Vec::new(), |files| files.uploaded.clone()),
        move |props, new| {
            if let Some(files) = playback_files_mut(props, part) {
                files.uploaded = new;
            }
        },
    );
    let one = move |role, name| One {
        role,
        name,
        drawing: None,
    };
    let (from_here, from_drive) = match part {
        PlaybackPart::Pictures => ("stream-playback-uploaded", "stream-playback-drive"),
        PlaybackPart::Songs => ("stream-music-uploaded", "stream-music-drive"),
    };
    let sources = vec![one(from_here, "Nahrané"), one(from_drive, "Google Drive")];
    let about_the_folder = match part {
        PlaybackPart::Pictures => {
            "Priečinok zdieľaj ako „ktokoľvek s odkazom“. Fotky a videá (MP4, WebM) sa hrajú v poradí ako na Drive, dookola."
        }
        PlaybackPart::Songs => {
            "Skladby (MP3, M4A, OGG, WAV, FLAC) hrajú dookola a výmena fotky ich nepreruší. V ukážke ich nepočuť, len na výstupe."
        }
    };
    let uploads = Uploads::new(ctx, part, uploaded);
    view! {
        <OneOf label="Odkiaľ sú súbory" value=source options=sources />
        <Show
            when=move || source.now.get() == 0
            fallback=move || view! {
                <Progress uploads=uploads />
                <FolderLink ctx=ctx link=link part=part>{about_the_folder}</FolderLink>
            }
        >
            <UploadedFiles uploads=uploads />
        </Show>
    }
}
