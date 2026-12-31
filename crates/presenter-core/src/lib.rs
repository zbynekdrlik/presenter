#![allow(
    clippy::missing_errors_doc,
    clippy::must_use_candidate,
    clippy::return_self_not_must_use
)]

//! Core domain models for the Presenter application.
//!
//! # Naming convention
//! - Unprefixed types (`Library`, `Presentation`, `Slide`, `SlideContent`) mean WORSHIP.
//! - Bible-prefixed types (`BiblePresentation`, `BiblePresentationSlide`) mean BIBLE.
//! - Bible has no library wrapper — there is exactly one bible per system.

pub mod ableset;
pub mod android_stage_announce;
pub mod android_stage_display;
pub mod audio;
pub mod bible;
pub mod html;
pub mod id;
pub mod interpreter_tips;
pub mod library;
pub mod listen;
pub mod live;
pub mod matching;
pub mod missing;
pub mod phone_shell;
pub mod playlist;
pub mod presentation;
pub mod resolume;
pub mod search;
pub mod slide;
pub mod stage_client;
pub mod stage_display;
pub mod stage_readiness;
pub mod stage_text_mode;
pub mod stream;
pub mod sync;
pub mod talk_summary;
pub mod timer;
pub mod video_source;
pub mod words;

pub mod feature_flags;

pub use ableset::{
    extract_song_prefix, normalize_title_for_mismatch, strip_song_prefix, AbleSetResolutionAttempt,
    AbleSetSettings, AbleSetSettingsDraft, AbleSetSettingsValidationError, AbleSetSongSnapshot,
    AbleSetStatusSnapshot, AbleSetTitleMismatch,
};
pub use android_stage_announce::{decide_announce, AnnounceAction, AnnounceRow};
pub use android_stage_display::{
    stage_app_install_action, AndroidStageDisplay, AndroidStageDisplayDraft,
    AndroidStageDisplayValidationError, StageAppInstallAction, DEFAULT_ADB_PORT,
    DEFAULT_LAUNCH_PACKAGE,
};
pub use bible::{
    BibleBroadcast, BiblePassage, BiblePreferences, BiblePreferencesDraft, BiblePresentation,
    BiblePresentationSlide, BiblePresentationSummary, BibleReference, BibleSlideOutput,
    BibleTranslation,
};
pub use feature_flags::FeatureFlags;
pub use id::{
    AndroidStageDisplayId, BiblePresentationId, BibleSlideId, LibraryId, PlaylistEntryId,
    PlaylistId, PresentationId, ResolumeHostId, SlideId, VideoSourceId,
};
pub use library::{Library, LibrarySummary, PresentationSummary};
pub use live::{InboundMessage, LiveEvent, Tell};
pub use playlist::{Playlist, PlaylistEntry};
pub use presentation::Presentation;
pub use resolume::{ResolumeHost, ResolumeHostDraft, ResolumeHostValidationError};
pub use search::{SearchMatchField, SearchResult, SearchResultKind};
pub use slide::{resolve_sequence, ResolvedSlide, Slide, SlideContent, SlideGroup, SlideText};
pub use stage_client::{NdiVideoDiag, StageClientSnapshot, StageClientStatus};
pub use stage_display::{
    is_api_stage_layout, StageDisplayLayout, StageDisplaySlide, StageDisplaySnapshot,
    StageLayoutRefusal, StagePlaylistEntry, StageState, UpcomingGroup,
    API_AMBIENT_STAGE_LAYOUT_CODE, API_STAGE_LAYOUT_CODE, DEFAULT_STAGE_LAYOUT_CODE,
};
pub use stage_readiness::{
    judge_display, layout_shows_video, wants_video, DisplayReading, DisplayVerdict,
    LauncherReading, VideoVerdict,
};
pub use stage_text_mode::{StageTextMode, UnknownStageTextMode};
pub use stream::{
    is_valid_drive_file_id, is_valid_drive_folder_id, is_valid_upload_id, parse_drive_folder_url,
    preset_name, slug_from_name, song_plate_title, validate_props, validate_scene_name,
    validate_slug, ActiveNameplate, AnimationPreset, ContentTransition, DriveFolder,
    DriveLinkError, Frame, ImageFit, Nameplate, NameplateKind, NameplateSource, Outline, PlainCopy,
    PlaybackFiles, PlaybackItem, PlaybackItemKind, PlaybackMusic, PlaybackPart, PlaybackPlaylist,
    PlaybackSong, PlaybackSource, SceneKind, Shadow, StreamAsset, StreamElementDef,
    StreamElementProps, StreamFont, StreamOutputDef, StreamOutputSummary, StreamPresetRef,
    StreamPresetSummary, StreamSceneDef, StreamShowState, StreamValidationError, TextAlign,
    TextBox, TextStyle, PLAYBACK_UPLOADED_MAX, RESERVED_STREAM_SLUGS, STREAM_DEFAULT_FADE_MS,
    STREAM_FONT_FAMILIES, STREAM_FRAME_POS_MAX_PCT, STREAM_FRAME_POS_MIN_PCT,
    STREAM_FRAME_SIZE_MAX_PCT, STREAM_LETTER_SPACING_MAX_EM, STREAM_LETTER_SPACING_MIN_EM,
    STREAM_NAMEPLATE_AUTO_HIDE_MAX_S, STREAM_OUTLINE_MAX_PX, STREAM_PLAYBACK_DEFAULT_IMAGE_SECONDS,
    STREAM_PLAYBACK_IMAGE_SECONDS_MAX, STREAM_PLAYBACK_IMAGE_SECONDS_MIN, STREAM_PRESET_NAME_MAX,
    STREAM_SCENE_NAME_MAX, STREAM_SLUG_MAX, STREAM_TRANSITION_MAX_MS, UPLOAD_ID_LEN,
};
pub use sync::{sync_id_for_name, LibraryMark, SongCopy, SongMark, SYNC_ID_NAMESPACE};
pub use timer::{
    format_countdown, format_elapsed, CountdownTimer, CountdownTimerSnapshot, PreachTimer,
    PreachTimerSnapshot, TimerCommand, TimerState, TimersOverview, TimersState,
};
pub use video_source::{ndi_name_parts, VideoSource, VideoSourceDraft, VideoSourceValidationError};

#[cfg(test)]
mod contract_tests;
#[cfg(test)]
mod tests;
