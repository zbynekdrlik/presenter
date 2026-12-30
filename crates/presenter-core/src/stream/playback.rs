//! #843: the PLAYBACK element — photos and videos played in a loop inside the
//! element's frame: those of a Google Drive folder, or uploaded ones (#1202).
//!
//! This module holds the pure pieces both sides share:
//! - [`parse_drive_folder_url`]: the operator pastes a Drive folder link; the
//!   server (validation + sync) and the editor (inline hint) read the folder id
//!   and the optional `resourcekey` from it the same way.
//! - [`PlaybackFiles`]: which of the two, the link and the uploaded files.
//! - the playlist DTOs the server answers on `GET /stream/api/playback` and the
//!   output page plays ([`PlaybackPlaylist`], [`PlaybackItem`]).
//! - [`PlaybackMusic`]: the music under the photos (#1185), files of its own.
//! - the playback-specific validation, called from `validate_props`.
//!
//! The files themselves (Drive, uploads, copies) are in `presenter-graphics`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::{ContentTransition, Frame, StreamElementProps, StreamValidationError};

/// Seconds a photo stays on screen when the element does not say otherwise.
pub const STREAM_PLAYBACK_DEFAULT_IMAGE_SECONDS: u32 = 5;
/// Shortest photo duration, in seconds.
pub const STREAM_PLAYBACK_IMAGE_SECONDS_MIN: u32 = 1;
/// Longest photo duration (10 minutes) — anything above is a typo.
pub const STREAM_PLAYBACK_IMAGE_SECONDS_MAX: u32 = 600;

/// The only host a folder link may name.
const DRIVE_HOST: &str = "drive.google.com";
/// Drive ids are at least 25 characters of `[-\w]` (live-checked on #843).
const DRIVE_FOLDER_ID_MIN_LEN: usize = 25;
/// Upper bound for any Drive id or resource key — a sanity cap, real ids are
/// 28–44 characters.
const DRIVE_ID_MAX_LEN: usize = 128;

/// serde default of `Playback.image_seconds`.
pub(super) fn default_image_seconds() -> u32 {
    STREAM_PLAYBACK_DEFAULT_IMAGE_SECONDS
}

/// serde default of `Playback.muted` — a stream graphic is silent unless the
/// operator turns the sound on.
pub(super) fn default_muted() -> bool {
    true
}

/// The most uploaded files one list may have: a page asks for them by their ids
/// in one address.
pub const PLAYBACK_UPLOADED_MAX: usize = 400;

/// Which of its files Playback plays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackSource {
    /// Also what an element from before the uploads (#1202) means.
    #[default]
    Drive,
    Uploaded,
}

/// Where Playback takes its files from. Both the link and the uploaded files stay
/// stored, so trying the other one loses nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct PlaybackFiles {
    pub source: PlaybackSource,
    /// The pasted link of a Drive folder; empty = none yet.
    pub source_url: String,
    /// The ids of uploaded files in the order they play. One that is there twice
    /// plays twice.
    pub uploaded: Vec<String>,
}

impl PlaybackFiles {
    /// Both, whichever plays: what is stored must be good.
    fn check(&self) -> Result<(), StreamValidationError> {
        if !self.source_url.trim().is_empty() {
            parse_drive_folder_url(&self.source_url)
                .map_err(|reason| StreamValidationError::InvalidDriveLink { reason })?;
        }
        if self.uploaded.len() > PLAYBACK_UPLOADED_MAX {
            return Err(StreamValidationError::TooManyUploads {
                count: self.uploaded.len(),
            });
        }
        match self.uploaded.iter().find(|id| !is_valid_upload_id(id)) {
            Some(id) => Err(StreamValidationError::NoUpload { id: id.clone() }),
            None => Ok(()),
        }
    }
}

/// How many letters of a sha256 an uploaded file is called by.
pub const UPLOAD_ID_LEN: usize = 16;

/// `true` for the id of an uploaded file: small hexadecimal letters.
pub fn is_valid_upload_id(id: &str) -> bool {
    id.len() == UPLOAD_ID_LEN
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The music under the photos and videos (#1185): its songs and how loud they
/// are, 0 to 1. The output's page plays it, not the element, so it goes on
/// whatever is drawn anew.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct PlaybackMusic {
    #[serde(flatten)]
    pub files: PlaybackFiles,
    pub volume: f32,
}

impl Default for PlaybackMusic {
    /// Quiet: it lies under a picture, and people talk over it.
    fn default() -> Self {
        Self {
            files: PlaybackFiles::default(),
            volume: 0.1,
        }
    }
}

/// A Drive folder named by a pasted link: its id plus the `resourcekey` an
/// older shared folder needs (without it the listing answers 401).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveFolder {
    pub id: String,
    pub resource_key: Option<String>,
}

/// Why a pasted text is not a usable Drive folder link.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DriveLinkError {
    #[error("Vlož odkaz na priečinok Google Drive")]
    Empty,
    #[error("Toto nie je odkaz na Google Drive")]
    NotDrive,
    #[error("Odkaz vedie na jeden súbor, treba odkaz na priečinok")]
    FileLink,
    #[error("Odkaz nevedie na priečinok")]
    NoFolderId,
    #[error("Odkaz na priečinok je poškodený, skopíruj ho znova")]
    InvalidId,
    #[error("Odkaz na priečinok je poškodený, skopíruj ho znova")]
    InvalidResourceKey,
}

/// `true` for a `[-\w]{min_len,128}` Drive id / resource key.
fn is_drive_token(token: &str, min_len: usize) -> bool {
    (min_len..=DRIVE_ID_MAX_LEN).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `true` for a Drive FILE id as the server addresses cached files with
/// (`/stream/playback/{folder_id}/{file_id}`): `[-\w]{1,128}`. Path segments
/// that fail this never reach the filesystem.
pub fn is_valid_drive_file_id(id: &str) -> bool {
    is_drive_token(id, 1)
}

/// `true` for a Drive FOLDER id: `[-\w]{25,128}`.
pub fn is_valid_drive_folder_id(id: &str) -> bool {
    is_drive_token(id, DRIVE_FOLDER_ID_MIN_LEN)
}

/// Read the folder id (and `resourcekey`) from a pasted Google Drive link.
///
/// Accepted (scheme optional, `http`/`https`, host `drive.google.com`):
/// - `/drive/folders/<ID>`, `/drive/u/<N>/folders/<ID>` and the older
///   `/drive/mobile/folders/<ID>`;
/// - `/open?id=<ID>`, `/folderview?id=<ID>`, `/embeddedfolderview?id=<ID>`.
///
/// `resourcekey` comes from the query string; any other query parameter
/// (`usp=sharing`, …) and a `#fragment` are ignored.
pub fn parse_drive_folder_url(url: &str) -> Result<DriveFolder, DriveLinkError> {
    let text = url.trim();
    if text.is_empty() {
        return Err(DriveLinkError::Empty);
    }
    let rest = strip_scheme(text);
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(authority_end);
    if !is_drive_host(authority) {
        return Err(DriveLinkError::NotDrive);
    }
    let tail = tail.split('#').next().unwrap_or_default();
    let (path, query) = match tail.split_once('?') {
        Some((path, query)) => (path, query),
        None => (tail, ""),
    };
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let id = folder_id_from(&segments, query)?;
    if !is_valid_drive_folder_id(id) {
        return Err(DriveLinkError::InvalidId);
    }
    let resource_key = match query_param(query, "resourcekey") {
        None | Some("") => None,
        Some(key) if is_drive_token(key, 1) => Some(key.to_string()),
        Some(_) => return Err(DriveLinkError::InvalidResourceKey),
    };
    Ok(DriveFolder {
        id: id.to_string(),
        resource_key,
    })
}

/// The text after an optional `http://` / `https://` (case-insensitive).
fn strip_scheme(text: &str) -> &str {
    for scheme in ["https://", "http://"] {
        // `get` (not `[..]`): a pasted text may start with a multi-byte char.
        let matches = text
            .get(..scheme.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme));
        if matches {
            return text.get(scheme.len()..).unwrap_or_default();
        }
    }
    text
}

/// `true` when the authority is `drive.google.com` (an optional `:port`
/// allowed, credentials not).
fn is_drive_host(authority: &str) -> bool {
    if authority.contains('@') {
        return false;
    }
    let host = authority.split(':').next().unwrap_or_default();
    host.eq_ignore_ascii_case(DRIVE_HOST)
}

/// The folder id named by the path segments (or the `id` query parameter).
fn folder_id_from<'a>(segments: &[&'a str], query: &'a str) -> Result<&'a str, DriveLinkError> {
    match segments {
        ["drive", "folders", id, ..]
        | ["drive", "u", _, "folders", id, ..]
        | ["drive", "mobile", "folders", id, ..] => Ok(*id),
        ["open"] | ["folderview"] | ["embeddedfolderview"] => {
            query_param(query, "id").ok_or(DriveLinkError::NoFolderId)
        }
        ["file", ..] | ["drive", "u", _, "file", ..] => Err(DriveLinkError::FileLink),
        _ => Err(DriveLinkError::NoFolderId),
    }
}

/// The first value of query parameter `name` (raw — Drive ids and resource keys
/// never need percent-decoding).
fn query_param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

/// Validate the playback (#843) fields. An EMPTY link and no uploaded files are
/// allowed: a freshly added element plays nothing yet. A link that is there must
/// name a Drive folder.
pub(super) fn validate_playback(props: &StreamElementProps) -> Result<(), StreamValidationError> {
    let StreamElementProps::Playback {
        files,
        frame,
        opacity,
        image_seconds,
        content_transition,
        music,
        ..
    } = props
    else {
        return Ok(());
    };
    files.check()?;
    music.files.check()?;
    if !(0.0..=1.0).contains(&music.volume) {
        return Err(StreamValidationError::VolumeOutOfRange {
            value: music.volume,
        });
    }
    validate_shared(frame, *opacity, content_transition)?;
    if !(STREAM_PLAYBACK_IMAGE_SECONDS_MIN..=STREAM_PLAYBACK_IMAGE_SECONDS_MAX)
        .contains(image_seconds)
    {
        return Err(StreamValidationError::ImageSecondsOutOfRange {
            value: *image_seconds,
        });
    }
    Ok(())
}

/// The frame / opacity / transition checks every visual kind shares.
fn validate_shared(
    frame: &Frame,
    opacity: f32,
    transition: &ContentTransition,
) -> Result<(), StreamValidationError> {
    super::validate_frame(frame)?;
    super::validate_opacity(opacity)?;
    super::validate_transition(transition)
}

// ---------------------------------------------------------------------------
// Playlist DTOs — `GET /stream/api/playback?url=<link>` and
// `GET /stream/api/playback/uploaded?ids=<id>.<id>`.
// ---------------------------------------------------------------------------

/// What a file is wanted for: to be seen, or to be heard under it (#1185).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackPart {
    Pictures,
    Songs,
}

/// What a playlist item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackItemKind {
    Image,
    Video,
}

/// What became of the copy for a browser without the licensed codecs (#1188):
/// OBS brings them, a plain Chromium does not, and there an `mp4` stays black
/// and an `m4a` silent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum PlainCopy {
    /// Every browser plays the file itself.
    #[default]
    NotNeeded,
    Making,
    Ready {
        url: String,
    },
    Failed {
        reason: String,
    },
}

impl PlainCopy {
    pub fn is_not_needed(&self) -> bool {
        *self == Self::NotNeeded
    }

    /// The address a browser can play: the original at `original` when it
    /// `has_codecs` or needs none, else the copy, else nothing. An empty `original`
    /// is a film that only its copy makes playable (#1202).
    pub fn address<'a>(&'a self, original: &'a str, has_codecs: bool) -> Option<&'a str> {
        match self {
            Self::NotNeeded => Some(original),
            _ if has_codecs && !original.is_empty() => Some(original),
            Self::Ready { url } => Some(url),
            Self::Making | Self::Failed { .. } => None,
        }
    }
}

/// One file that is seen, in the order of the folder or of the element's list.
/// `url` is the server's own (`/stream/playback/{folder}/{file}?v=…`), empty for a
/// film that only its copy makes playable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackItem {
    pub file_id: String,
    pub kind: PlaybackItemKind,
    pub name: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "PlainCopy::is_not_needed")]
    pub copy: PlainCopy,
    /// Where its small picture is, for a list of many: of an uploaded one (#1202).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub small: Option<String>,
}

/// One song, in the same order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSong {
    pub file_id: String,
    pub name: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "PlainCopy::is_not_needed")]
    pub copy: PlainCopy,
}

/// What there is to play: of one Drive folder the cached items, when they were
/// last synced, the last sync error (the last good items keep playing), and
/// whether a sync of this folder is queued or running right now; of the uploaded
/// files those that were asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackPlaylist {
    pub folder_id: String,
    pub items: Vec<PlaybackItem>,
    /// The songs (#1185), apart from what is seen.
    #[serde(default)]
    pub songs: Vec<PlaybackSong>,
    #[serde(default)]
    pub synced_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub syncing: bool,
}

impl PlaybackPlaylist {
    /// `(photos, videos)` in the playlist — the editor's status line.
    pub fn counts(&self) -> (usize, usize) {
        let videos = self
            .items
            .iter()
            .filter(|item| item.kind == PlaybackItemKind::Video)
            .count();
        (self.items.len() - videos, videos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::{validate_props, ImageFit};
    use serde_json::json;

    const ID: &str = "1AbCdEfGhIjKlMnOpQrStUvWxYz_-012";

    fn ok(url: &str) -> DriveFolder {
        parse_drive_folder_url(url).unwrap_or_else(|e| panic!("{url}: {e}"))
    }

    #[test]
    fn folder_paths_are_parsed() {
        for url in [
            format!("https://drive.google.com/drive/folders/{ID}"),
            format!("https://drive.google.com/drive/folders/{ID}?usp=sharing"),
            format!("https://drive.google.com/drive/u/1/folders/{ID}"),
            // Older mobile share links.
            format!("https://drive.google.com/drive/mobile/folders/{ID}?usp=sharing"),
            format!("http://DRIVE.google.com/drive/folders/{ID}/"),
            format!("drive.google.com/drive/folders/{ID}#grid"),
            format!("  https://drive.google.com/drive/folders/{ID}  "),
            format!("https://drive.google.com:443/drive/folders/{ID}"),
        ] {
            assert_eq!(
                ok(&url),
                DriveFolder {
                    id: ID.to_string(),
                    resource_key: None
                },
                "{url}"
            );
        }
    }

    #[test]
    fn id_query_paths_are_parsed() {
        for path in ["open", "folderview", "embeddedfolderview"] {
            let url = format!("https://drive.google.com/{path}?id={ID}");
            assert_eq!(ok(&url).id, ID, "{url}");
        }
        // `id` is found among other parameters, in any position.
        let url = format!("https://drive.google.com/open?usp=x&id={ID}&authuser=0");
        assert_eq!(ok(&url).id, ID);
    }

    #[test]
    fn resource_key_comes_from_the_query() {
        let url = format!("https://drive.google.com/drive/folders/{ID}?resourcekey=0-SynthKey_AAA");
        assert_eq!(ok(&url).resource_key.as_deref(), Some("0-SynthKey_AAA"));
        let url =
            format!("https://drive.google.com/embeddedfolderview?id={ID}&resourcekey=0-abc_DEF");
        assert_eq!(ok(&url).resource_key.as_deref(), Some("0-abc_DEF"));
        // An empty key is the same as none.
        let url = format!("https://drive.google.com/drive/folders/{ID}?resourcekey=");
        assert_eq!(ok(&url).resource_key, None);
    }

    #[test]
    fn junk_links_are_refused_with_the_reason() {
        let cases = [
            ("", DriveLinkError::Empty),
            ("   ", DriveLinkError::Empty),
            (
                "https://example.com/drive/folders/x",
                DriveLinkError::NotDrive,
            ),
            (
                "https://docs.google.com/drive/folders/x",
                DriveLinkError::NotDrive,
            ),
            (
                "https://user@drive.google.com/drive/folders/x",
                DriveLinkError::NotDrive,
            ),
            ("https://drive.google.com/", DriveLinkError::NoFolderId),
            ("https://drive.google.com/open", DriveLinkError::NoFolderId),
            (
                "https://drive.google.com/drive/my-drive",
                DriveLinkError::NoFolderId,
            ),
            (
                "https://drive.google.com/drive/folders/short",
                DriveLinkError::InvalidId,
            ),
            (
                "https://drive.google.com/drive/folders/1AbCdEfGhIjKlMnOpQrStUvWx%20z",
                DriveLinkError::InvalidId,
            ),
        ];
        for (url, want) in cases {
            assert_eq!(parse_drive_folder_url(url), Err(want), "{url:?}");
        }
        let file = format!("https://drive.google.com/file/d/{ID}/view?usp=sharing");
        assert_eq!(parse_drive_folder_url(&file), Err(DriveLinkError::FileLink));
        let bad_key = format!("https://drive.google.com/drive/folders/{ID}?resourcekey=a%2Fb");
        assert_eq!(
            parse_drive_folder_url(&bad_key),
            Err(DriveLinkError::InvalidResourceKey)
        );
    }

    #[test]
    fn id_validators() {
        assert!(is_valid_drive_folder_id(ID));
        assert!(!is_valid_drive_folder_id("short_id"));
        assert!(!is_valid_drive_folder_id(&"a".repeat(129)));
        assert!(is_valid_drive_file_id("x"));
        assert!(is_valid_drive_file_id("1SynthFile-id_AAAAAAAAAAAAAAAAAA"));
        assert!(!is_valid_drive_file_id(""));
        assert!(!is_valid_drive_file_id("../etc"));
        assert!(!is_valid_drive_file_id("a/b"));
        assert!(!is_valid_drive_file_id("a.mp4"));
    }

    fn frame() -> Frame {
        Frame {
            x_pct: 10.0,
            y_pct: 10.0,
            w_pct: 40.0,
            h_pct: 40.0,
        }
    }

    fn from_drive(link: &str) -> PlaybackFiles {
        PlaybackFiles {
            source_url: link.to_string(),
            ..PlaybackFiles::default()
        }
    }

    fn playback(url: &str) -> StreamElementProps {
        StreamElementProps::Playback {
            files: from_drive(url),
            fit: ImageFit::Cover,
            frame: frame(),
            opacity: 1.0,
            image_seconds: 7,
            muted: true,
            content_transition: ContentTransition::Fade { duration_ms: 400 },
            music: PlaybackMusic::default(),
        }
    }

    #[test]
    fn playback_round_trips_with_the_kind_tag() {
        let props = playback(&format!("https://drive.google.com/drive/folders/{ID}"));
        let value = serde_json::to_value(&props).expect("serialize");
        assert_eq!(value["kind"], json!("playback"));
        assert_eq!(value["image_seconds"], json!(7));
        assert_eq!(value["source_url"], json!(props_url(&props)));
        assert_eq!(value["frame"]["wPct"], json!(40.0));
        let parsed: StreamElementProps = serde_json::from_value(value).expect("deserialize");
        assert_eq!(parsed, props);
        assert_eq!(parsed.kind_str(), "playback");
        assert!(parsed.font_families().is_empty());
    }

    fn props_url(props: &StreamElementProps) -> String {
        match props {
            StreamElementProps::Playback { files, .. } => files.source_url.clone(),
            other => panic!("expected playback, got {other:?}"),
        }
    }

    #[test]
    fn omitted_seconds_muted_transition_and_music_take_their_defaults() {
        let wire = json!({
            "kind": "playback",
            "source_url": "",
            "fit": "contain",
            "frame": { "xPct": 0, "yPct": 0, "wPct": 100, "hPct": 100 },
            "opacity": 1.0
        });
        match serde_json::from_value::<StreamElementProps>(wire).expect("parse") {
            StreamElementProps::Playback {
                image_seconds,
                muted,
                content_transition,
                music,
                files,
                ..
            } => {
                assert_eq!(files, PlaybackFiles::default());
                assert_eq!(image_seconds, STREAM_PLAYBACK_DEFAULT_IMAGE_SECONDS);
                assert!(muted);
                assert_eq!(content_transition, ContentTransition::default());
                assert_eq!(music, PlaybackMusic::default());
                assert_eq!((music.files.source_url.as_str(), music.volume), ("", 0.1));
            }
            other => panic!("expected playback, got {other:?}"),
        }
    }

    #[test]
    fn validation_accepts_an_empty_or_a_folder_link() {
        assert_eq!(validate_props(&playback(""), &[]), Ok(()));
        assert_eq!(validate_props(&playback("  "), &[]), Ok(()));
        let url = format!("https://drive.google.com/drive/folders/{ID}");
        assert_eq!(validate_props(&playback(&url), &[]), Ok(()));
    }

    #[test]
    fn validation_refuses_junk() {
        assert_eq!(
            validate_props(&playback("https://example.com/x"), &[]),
            Err(StreamValidationError::InvalidDriveLink {
                reason: DriveLinkError::NotDrive
            })
        );
        let url = format!("https://drive.google.com/drive/folders/{ID}");
        let with = |f: &dyn Fn(&mut StreamElementProps)| {
            let mut props = playback(&url);
            f(&mut props);
            validate_props(&props, &[])
        };
        let set_seconds = |value: u32| {
            move |p: &mut StreamElementProps| {
                if let StreamElementProps::Playback { image_seconds, .. } = p {
                    *image_seconds = value;
                }
            }
        };
        assert_eq!(
            with(&set_seconds(0)),
            Err(StreamValidationError::ImageSecondsOutOfRange { value: 0 })
        );
        assert_eq!(
            with(&set_seconds(601)),
            Err(StreamValidationError::ImageSecondsOutOfRange { value: 601 })
        );
        assert_eq!(with(&set_seconds(1)), Ok(()));
        assert_eq!(with(&set_seconds(600)), Ok(()));
        assert!(matches!(
            with(&|p: &mut StreamElementProps| {
                if let StreamElementProps::Playback { opacity, .. } = p {
                    *opacity = 1.5;
                }
            }),
            Err(StreamValidationError::OpacityOutOfRange { .. })
        ));
        assert!(matches!(
            with(&|p: &mut StreamElementProps| {
                if let StreamElementProps::Playback { frame, .. } = p {
                    frame.w_pct = 0.0;
                }
            }),
            Err(StreamValidationError::NonPositiveFrameSize { .. })
        ));
        assert!(matches!(
            with(&|p: &mut StreamElementProps| {
                if let StreamElementProps::Playback {
                    content_transition, ..
                } = p
                {
                    *content_transition = ContentTransition::FadeThrough {
                        duration_ms: 20_000,
                    };
                }
            }),
            Err(StreamValidationError::TransitionTooLong { .. })
        ));
    }

    #[test]
    fn the_music_is_a_folder_of_its_own_with_a_volume() {
        let with = |link: &str, volume: f32| {
            let mut props = playback("");
            if let StreamElementProps::Playback { music, .. } = &mut props {
                *music = PlaybackMusic {
                    files: from_drive(link),
                    volume,
                };
            }
            props
        };
        let folder = format!("https://drive.google.com/drive/folders/{ID}");
        let props = with(&folder, 0.077);
        assert_eq!(validate_props(&props, &[]), Ok(()));
        let value = serde_json::to_value(&props).expect("serialize");
        assert_eq!(value["music"]["source_url"], json!(folder));
        let back: StreamElementProps = serde_json::from_value(value).expect("deserialize");
        assert_eq!(back, props);
        assert_eq!(validate_props(&with("", 0.0), &[]), Ok(()));
        assert_eq!(validate_props(&with("", 1.0), &[]), Ok(()));
        assert_eq!(
            validate_props(&with("https://example.com/x", 0.1), &[]),
            Err(StreamValidationError::InvalidDriveLink {
                reason: DriveLinkError::NotDrive
            })
        );
        for value in [-0.1, 1.1] {
            assert_eq!(
                validate_props(&with(&folder, value), &[]),
                Err(StreamValidationError::VolumeOutOfRange { value })
            );
        }
    }

    /// #1202: what an element from before the uploads says still means the same, and
    /// what it says now is beside the link, not under a name of its own.
    #[test]
    fn uploaded_files_are_stored_beside_the_link() {
        let link = format!("https://drive.google.com/drive/folders/{ID}");
        let id = |letter: &str| letter.repeat(UPLOAD_ID_LEN);
        let mut props = playback(&link);
        if let StreamElementProps::Playback { files, music, .. } = &mut props {
            files.source = PlaybackSource::Uploaded;
            files.uploaded = vec![id("a"), id("0"), id("a")];
            music.files.source = PlaybackSource::Uploaded;
            music.files.uploaded = vec![id("f")];
        }
        assert_eq!(validate_props(&props, &[]), Ok(()));
        let value = serde_json::to_value(&props).expect("serialize");
        assert_eq!(value["source"], json!("uploaded"));
        assert_eq!(value["source_url"], json!(link));
        assert_eq!(value["uploaded"], json!([id("a"), id("0"), id("a")]));
        assert_eq!(value["music"]["uploaded"], json!([id("f")]));
        assert_eq!(value["files"], json!(null));
        let back: StreamElementProps = serde_json::from_value(value.clone()).expect("read");
        assert_eq!(back, props);

        let mut before = value;
        let fields = before.as_object_mut().expect("an object");
        fields.remove("source");
        fields.remove("uploaded");
        let StreamElementProps::Playback { files, .. } =
            serde_json::from_value(before).expect("read")
        else {
            panic!("a playback element");
        };
        assert_eq!(files, from_drive(&link));
    }

    #[test]
    fn only_ids_of_uploaded_files_can_be_stored() {
        let with = |ids: Vec<String>, in_the_music: bool| {
            let mut props = playback("");
            if let StreamElementProps::Playback { files, music, .. } = &mut props {
                let list = if in_the_music {
                    &mut music.files
                } else {
                    files
                };
                list.uploaded = ids;
            }
            validate_props(&props, &[])
        };
        let good = "0123456789abcdef".to_string();
        assert_eq!(
            with(vec![good.clone(); PLAYBACK_UPLOADED_MAX], false),
            Ok(())
        );
        let count = PLAYBACK_UPLOADED_MAX + 1;
        assert_eq!(
            with(vec![good.clone(); count], false),
            Err(StreamValidationError::TooManyUploads { count })
        );
        for id in [
            "",
            "../manifest",
            "0123456789ABCDEF",
            "0123456789abcde",
            "a.b",
        ] {
            for in_the_music in [false, true] {
                assert_eq!(
                    with(vec![good.clone(), id.to_string()], in_the_music),
                    Err(StreamValidationError::NoUpload { id: id.to_string() }),
                    "{id:?}"
                );
            }
        }
    }

    #[test]
    fn playlist_counts_photos_and_videos() {
        let item = |kind| PlaybackItem {
            file_id: "f".to_string(),
            kind,
            name: "n".to_string(),
            url: "/u".to_string(),
            copy: PlainCopy::NotNeeded,
            small: None,
        };
        let playlist = PlaybackPlaylist {
            folder_id: ID.to_string(),
            items: vec![
                item(PlaybackItemKind::Image),
                item(PlaybackItemKind::Video),
                item(PlaybackItemKind::Image),
            ],
            songs: vec![PlaybackSong {
                file_id: "s".to_string(),
                name: "n".to_string(),
                url: "/s".to_string(),
                copy: PlainCopy::Making,
            }],
            synced_at: None,
            error: None,
            syncing: false,
        };
        assert_eq!(playlist.counts(), (2, 1));
        let value = serde_json::to_value(&playlist).expect("serialize");
        assert_eq!(value["folderId"], json!(ID));
        assert_eq!(value["items"][1]["kind"], json!("video"));
        assert_eq!(value["items"][0]["fileId"], json!("f"));
        assert_eq!(value["songs"][0]["fileId"], json!("s"));
        assert_eq!(value["songs"][0]["copy"], json!({ "state": "making" }));
        assert_eq!(value["items"][0].get("copy"), None);
        assert_eq!(value["syncedAt"], json!(null));
        assert_eq!(value["syncing"], json!(false));
    }

    /// A browser with the codecs goes on with the original, also while there is a
    /// copy; one without them gets the copy or nothing, never a black picture.
    #[test]
    fn a_browser_gets_the_address_it_can_play() {
        let ready = PlainCopy::Ready {
            url: "/copy".to_string(),
        };
        let failed = PlainCopy::Failed {
            reason: "x".to_string(),
        };
        for copy in [&ready, &failed, &PlainCopy::Making, &PlainCopy::NotNeeded] {
            assert_eq!(copy.address("/u", true), Some("/u"), "{copy:?}");
        }
        assert_eq!(ready.address("/u", false), Some("/copy"));
        assert_eq!(PlainCopy::NotNeeded.address("/u", false), Some("/u"));
        assert_eq!(PlainCopy::Making.address("/u", false), None);
        assert_eq!(failed.address("/u", false), None);
    }
}
