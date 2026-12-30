//! Pure texts of the playback element form (#843): the inline hint for a
//! pasted link and the status line of the files. Host-tested; Slovak like the rest of
//! the editor.

use chrono::{DateTime, Utc};
use presenter_core::{
    parse_drive_folder_url, DriveLinkError, PlainCopy, PlaybackPart, PlaybackPlaylist,
};

use presenter_core::words::counted;

/// Why a non-empty pasted link cannot be used, in plain Slovak; `None` for an
/// empty field (nothing to complain about yet) or a usable folder link.
pub fn link_problem(url: &str) -> Option<&'static str> {
    if url.trim().is_empty() {
        return None;
    }
    let err = parse_drive_folder_url(url).err()?;
    Some(match err {
        DriveLinkError::Empty => return None,
        DriveLinkError::NotDrive => "Toto nie je odkaz na Google Drive (drive.google.com).",
        DriveLinkError::FileLink => "Toto je odkaz na jeden súbor — vlož odkaz na celý priečinok.",
        DriveLinkError::NoFolderId | DriveLinkError::InvalidId => {
            "V odkaze chýba priečinok — skopíruj ho cez Zdieľať › Kopírovať odkaz."
        }
        DriveLinkError::InvalidResourceKey => "Odkaz má poškodený resourcekey — skopíruj ho znova.",
    })
}

/// What the status line shows (`state` is the `data-state` E2E hook).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusLine {
    pub state: &'static str,
    pub text: String,
}

/// `N fotiek / M videí` with Slovak plural forms (1 / 2–4 / other).
pub fn counts_text(photos: usize, videos: usize) -> String {
    format!(
        "{} / {}",
        counted(photos, "fotka", "fotky", "fotiek"),
        counted(videos, "video", "videá", "videí")
    )
}

fn counts_of(part: PlaybackPart, playlist: &PlaybackPlaylist) -> String {
    match part {
        PlaybackPart::Pictures => {
            let (photos, videos) = playlist.counts();
            counts_text(photos, videos)
        }
        PlaybackPart::Songs => songs_text(playlist.songs.len()),
    }
}

pub fn songs_text(songs: usize) -> String {
    counted(songs, "skladba", "skladby", "skladieb")
}

/// What each file is called, and what became of its copy (#1188).
fn copies_of(part: PlaybackPart, playlist: &PlaybackPlaylist) -> Vec<(&str, &PlainCopy)> {
    match part {
        PlaybackPart::Pictures => {
            let items = playlist.items.iter();
            items.map(|item| (item.name.as_str(), &item.copy)).collect()
        }
        PlaybackPart::Songs => {
            let songs = playlist.songs.iter();
            songs.map(|song| (song.name.as_str(), &song.copy)).collect()
        }
    }
}

fn has_nothing(part: PlaybackPart, playlist: &PlaybackPlaylist) -> bool {
    match part {
        PlaybackPart::Pictures => playlist.items.is_empty(),
        PlaybackPart::Songs => playlist.songs.is_empty(),
    }
}

/// The status line for a valid link. `playlist` is `None` while the first
/// fetch is in flight; `time` formats the sync time (local `HH:MM` in the
/// browser, fixed in tests).
pub fn status_line(
    part: PlaybackPart,
    playlist: Option<&PlaybackPlaylist>,
    time: impl Fn(DateTime<Utc>) -> String,
) -> StatusLine {
    let Some(playlist) = playlist else {
        return StatusLine {
            state: "loading",
            text: "Načítavam stav…".to_string(),
        };
    };
    let counts = counts_of(part, playlist);
    if playlist.syncing {
        let text = if has_nothing(part, playlist) {
            "Synchronizujem priečinok…".to_string()
        } else {
            format!("Synchronizujem priečinok… (zatiaľ {counts})")
        };
        return StatusLine {
            state: "syncing",
            text,
        };
    }
    if let Some(error) = &playlist.error {
        let text = if has_nothing(part, playlist) {
            format!("Chyba: {error}")
        } else {
            format!("Chyba: {error} — hrá posledný stav: {counts}")
        };
        return StatusLine {
            state: "error",
            text,
        };
    }
    match playlist.synced_at {
        Some(at) => with_copies(
            format!("{counts}, synchronizované {}", time(at)),
            &copies_of(part, playlist),
        ),
        None => StatusLine {
            state: "unsynced",
            text: "Zatiaľ nesynchronizované — ulož prvok alebo klikni Obnoviť.".to_string(),
        },
    }
}

/// The folder is here; what is said of its copies (#1188). They are for the
/// programs whose browser lacks the licensed codecs: OBS plays without them.
pub fn with_copies(synced: String, copies: &[(&str, &PlainCopy)]) -> StatusLine {
    let making = copies
        .iter()
        .filter(|(_, copy)| **copy == PlainCopy::Making)
        .count();
    if making > 0 {
        let files = counted(
            making,
            "súbor sa ešte pripravuje",
            "súbory sa ešte pripravujú",
            "súborov sa ešte pripravuje",
        );
        return StatusLine {
            state: "copying",
            text: format!("{synced}. {files} pre iné programy než OBS, v OBS už hrá všetko."),
        };
    }
    let failed = copies.iter().find_map(|(name, copy)| match copy {
        PlainCopy::Failed { reason } => Some((name, reason)),
        _ => None,
    });
    match failed {
        Some((name, reason)) => StatusLine {
            state: "copy-failed",
            text: format!(
                "{synced}. V OBS hrá všetko, v iných programoch nebude hrať {name}: {reason}."
            ),
        },
        None => StatusLine {
            state: "synced",
            text: synced,
        },
    }
}

/// A failure read this many times after a save is no longer the one from before
/// it: the worker begins about two seconds after the save.
const OLD_FAILURE_POLLS: u32 = 4;

/// Whether the state can still change by itself after it was read `polls` times
/// before: the folder is being read, or a saved link was not reached yet.
pub fn should_poll(playlist: &PlaybackPlaylist, polls: u32) -> bool {
    let copying = |part| {
        let copies = copies_of(part, playlist);
        copies.iter().any(|(_, copy)| **copy == PlainCopy::Making)
    };
    playlist.syncing
        || copying(PlaybackPart::Pictures)
        || copying(PlaybackPart::Songs)
        || match playlist.error {
            Some(_) => polls < OLD_FAILURE_POLLS,
            None => playlist.synced_at.is_none(),
        }
}

/// The wait before status poll number `polls` (0-based): every 2 s for the
/// first half minute, then every 5 s for two minutes, then every 15 s — it
/// backs off, but never gives up while the status can still change.
pub fn poll_delay_ms(polls: u32) -> u32 {
    match polls {
        0..=14 => 2_000,
        15..=38 => 5_000,
        _ => 15_000,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::{PlaybackItem, PlaybackItemKind, PlaybackSong};

    const LINK: &str = "https://drive.google.com/drive/folders/1AbCdEfGhIjKlMnOpQrStUvWxYz012";

    fn playlist(photos: usize, videos: usize) -> PlaybackPlaylist {
        let item = |kind| PlaybackItem {
            file_id: "f".to_string(),
            kind,
            name: "n".to_string(),
            url: "/u".to_string(),
            copy: PlainCopy::NotNeeded,
            small: None,
        };
        let mut items: Vec<PlaybackItem> =
            (0..photos).map(|_| item(PlaybackItemKind::Image)).collect();
        items.extend((0..videos).map(|_| item(PlaybackItemKind::Video)));
        PlaybackPlaylist {
            folder_id: "F".to_string(),
            items,
            songs: Vec::new(),
            synced_at: None,
            error: None,
            syncing: false,
        }
    }

    fn fixed(_: DateTime<Utc>) -> String {
        "10:15".to_string()
    }

    #[test]
    fn link_problems_are_explained() {
        assert_eq!(link_problem(""), None);
        assert_eq!(link_problem("   "), None);
        assert_eq!(link_problem(LINK), None);
        assert!(link_problem("https://example.com/x").is_some_and(|m| m.contains("Google Drive")));
        assert!(link_problem(
            "https://drive.google.com/file/d/1AbCdEfGhIjKlMnOpQrStUvWxYz012/view"
        )
        .is_some_and(|m| m.contains("jeden súbor")));
        assert!(link_problem("https://drive.google.com/drive/my-drive")
            .is_some_and(|m| m.contains("chýba priečinok")));
    }

    #[test]
    fn counts_use_slovak_plurals() {
        assert_eq!(counts_text(0, 0), "0 fotiek / 0 videí");
        assert_eq!(counts_text(1, 1), "1 fotka / 1 video");
        assert_eq!(counts_text(3, 2), "3 fotky / 2 videá");
        assert_eq!(counts_text(12, 5), "12 fotiek / 5 videí");
    }

    #[test]
    fn the_status_line_follows_the_sync_state() {
        assert_eq!(
            status_line(PlaybackPart::Pictures, None, fixed).state,
            "loading"
        );

        let mut synced = playlist(2, 1);
        synced.synced_at = Some(Utc::now());
        assert_eq!(
            status_line(PlaybackPart::Pictures, Some(&synced), fixed),
            StatusLine {
                state: "synced",
                text: "2 fotky / 1 video, synchronizované 10:15".to_string(),
            }
        );

        let mut syncing = playlist(0, 0);
        syncing.syncing = true;
        assert_eq!(
            status_line(PlaybackPart::Pictures, Some(&syncing), fixed).state,
            "syncing"
        );

        let mut failed = synced.clone();
        failed.error = Some("priečinok nie je verejný".to_string());
        let line = status_line(PlaybackPart::Pictures, Some(&failed), fixed);
        assert_eq!(line.state, "error");
        assert!(line.text.contains("nie je verejný") && line.text.contains("2 fotky"));

        assert_eq!(
            status_line(PlaybackPart::Pictures, Some(&playlist(0, 0)), fixed).state,
            "unsynced"
        );
    }

    /// A folder of songs only is no empty folder for the music, and the other
    /// way round.
    #[test]
    fn a_folder_counts_what_it_is_wanted_for() {
        let mut list = playlist(2, 0);
        let song = PlaybackSong {
            file_id: "s".to_string(),
            name: "n".to_string(),
            url: "/s".to_string(),
            copy: PlainCopy::NotNeeded,
        };
        list.songs = vec![song.clone(), song];
        list.synced_at = Some(Utc::now());
        let line = |part, list: &PlaybackPlaylist| status_line(part, Some(list), fixed).text;
        assert_eq!(
            line(PlaybackPart::Songs, &list),
            "2 skladby, synchronizované 10:15"
        );
        assert_eq!(
            line(PlaybackPart::Pictures, &list),
            "2 fotky / 0 videí, synchronizované 10:15"
        );
        list.syncing = true;
        list.items.clear();
        assert!(line(PlaybackPart::Songs, &list).contains("zatiaľ 2 skladby"));
        assert!(!line(PlaybackPart::Pictures, &list).contains("zatiaľ"));
    }

    /// #1188: the line says what is still being converted and what will not play,
    /// and the form reads on until it is over.
    #[test]
    fn the_line_says_what_became_of_the_copies() {
        let mut list = playlist(1, 2);
        list.synced_at = Some(Utc::now());
        list.items[1].copy = PlainCopy::Making;
        list.items[2].name = "film.mp4".to_string();
        list.items[2].copy = PlainCopy::Failed {
            reason: "na počítači chýba program na prevod (ffmpeg)".to_string(),
        };
        let line = |list: &PlaybackPlaylist| status_line(PlaybackPart::Pictures, Some(list), fixed);
        let copying = line(&list);
        assert_eq!(copying.state, "copying");
        assert!(copying.text.starts_with("1 fotka / 2 videá, "));
        assert!(copying.text.ends_with(
            ". 1 súbor sa ešte pripravuje pre iné programy než OBS, v OBS už hrá všetko."
        ));
        assert!(should_poll(&list, 9));

        list.items[1].copy = PlainCopy::Ready {
            url: "/c".to_string(),
        };
        let failed = line(&list);
        assert_eq!(failed.state, "copy-failed");
        assert!(failed
            .text
            .contains(". V OBS hrá všetko, v iných programoch nebude hrať film.mp4: na počítači"));
        assert!(!should_poll(&list, 9));
        // The music of the same folder has nothing to say of the films.
        let music = status_line(PlaybackPart::Songs, Some(&list), fixed);
        assert_eq!(music.state, "synced");

        list.items.pop();
        assert_eq!(line(&list).state, "synced");
    }

    #[test]
    fn polling_backs_off_but_never_stops() {
        assert_eq!(poll_delay_ms(0), 2_000);
        assert_eq!(poll_delay_ms(14), 2_000);
        assert_eq!(poll_delay_ms(15), 5_000);
        assert_eq!(poll_delay_ms(38), 5_000);
        assert_eq!(poll_delay_ms(39), 15_000);
        assert_eq!(poll_delay_ms(u32::MAX), 15_000);
    }

    #[test]
    fn the_form_polls_until_the_sync_settled() {
        let mut list = playlist(0, 0);
        assert!(should_poll(&list, 9), "saved, not reached yet");
        list.syncing = true;
        assert!(should_poll(&list, 9));
        list.syncing = false;
        list.synced_at = Some(Utc::now());
        assert!(!should_poll(&list, 9));
        list.synced_at = None;
        list.error = Some("x".to_string());
        assert!(!should_poll(&list, 9));
    }

    #[test]
    fn right_after_a_save_the_old_failure_is_not_the_last_word() {
        let mut list = playlist(0, 0);
        list.error = Some("priečinok nie je verejný".to_string());
        assert!(should_poll(&list, 0), "the worker begins a moment later");
        assert!(should_poll(&list, 3));
        assert!(!should_poll(&list, 4), "it failed again");
    }
}
