//! #1092 (Requested by dcontroller#294): is a stage TV on and doing its event
//! job? One verdict per Android stage display, for the rig-service contract v2
//! status (`GET /api/status`) that dcontroller's venue readiness reads before a
//! rig test grades anything. Pure: the server hands in what it already holds
//! (the TV page's connection, the selected layout, the launcher's last read).

use chrono::{DateTime, Duration, Utc};

use crate::stage_client::{StageClientSnapshot, StageClientStatus};
use crate::stage_display::{API_AMBIENT_STAGE_LAYOUT_CODE, API_STAGE_LAYOUT_CODE};

/// A heartbeat older than this is no live page, whatever the status says
/// (the status is moved by a ticker; this read does not depend on it).
pub const HEARTBEAT_FRESH_SECS: i64 = 30;
/// The page reports its video with every heartbeat; an older report is stale.
pub const VIDEO_REPORT_FRESH_SECS: i64 = 20;
/// The last presented frame must be younger than this for the video to flow.
pub const FRAME_FRESH_MS: f64 = 3000.0;
/// The launcher confirms the stage app in front about every 20 s.
pub const LAUNCHER_FRESH_SECS: i64 = 90;

/// The layouts whose stage page plays the NDI video full screen.
pub fn layout_shows_video(code: &str) -> bool {
    code == "ndi-fullscreen" || code == API_AMBIENT_STAGE_LAYOUT_CODE
}

/// The layouts whose stage page asks for the NDI video at all: full screen, or
/// behind the lyrics (`api`) and the countdown (`timer`).
fn layout_opens_video(code: &str) -> bool {
    layout_shows_video(code) || code == API_STAGE_LAYOUT_CODE || code == "timer"
}

/// The Android launcher's last read of the TV (adb), as the server holds it.
#[derive(Debug, Clone, Copy)]
pub struct LauncherReading<'a> {
    /// The launcher's state is `running` (our stage app confirmed in front).
    pub running: bool,
    pub last_success: Option<DateTime<Utc>>,
    pub last_error: Option<&'a str>,
}

/// Everything one display's verdict is made of.
#[derive(Debug, Clone, Copy)]
pub struct DisplayReading<'a> {
    /// The Settings row is switched on.
    pub enabled: bool,
    /// A stage page has bound itself to the row (#1062), so its connection
    /// can be found at all.
    pub bound: bool,
    /// The bound page's connection, if the server holds one.
    pub connection: Option<&'a StageClientSnapshot>,
    /// The layout the operator selected.
    pub selected_layout: &'a str,
    pub launcher: LauncherReading<'a>,
    pub now: DateTime<Utc>,
}

/// The video as the TV page last reported it.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoVerdict {
    pub flowing: bool,
    pub last_frame_age_ms: Option<f64>,
    pub frames_decoded: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayVerdict {
    pub ok: bool,
    /// Why not, in the owner's language; empty when `ok`.
    pub problems: Vec<String>,
    /// The page has a live connection.
    pub connected: bool,
    /// The layout the page shows (while connected).
    pub layout: Option<String>,
    /// Only on a video layout.
    pub video: Option<VideoVerdict>,
}

/// The verdict: ok only when the row is on, its page is connected with a
/// fresh heartbeat, shows the selected layout and, on a video layout, plays
/// frames. When an enabled row is not ok, the launcher's read says why the TV
/// may be dark (it never dials a disabled row, so it has nothing to say there).
pub fn judge_display(reading: &DisplayReading<'_>) -> DisplayVerdict {
    let mut problems = Vec::new();
    if !reading.enabled {
        problems.push("displej je vypnutý v Nastaveniach Presentera".to_string());
    }
    if !reading.bound {
        problems.push("k displeju sa ešte nespárovala žiadna stránka".to_string());
    }
    let live = reading
        .connection
        .filter(|connection| is_live(connection, reading.now));
    let layout = live.map(|connection| connection.layout_code.clone());
    let video = live
        .filter(|_| layout_shows_video(reading.selected_layout))
        .map(|connection| judge_video(connection, reading.now, &mut problems));
    match (live, &layout) {
        (None, _) if reading.bound => {
            problems.push("stránka displeja nie je pripojená".to_string())
        }
        (Some(_), Some(shown)) if shown != reading.selected_layout => problems.push(format!(
            "ukazuje layout {shown}, zvolený je {}",
            reading.selected_layout
        )),
        _ => {}
    }
    if reading.enabled && !problems.is_empty() {
        if let Some(reason) = launcher_reason(&reading.launcher, reading.now) {
            problems.push(reason);
        }
    }
    DisplayVerdict {
        ok: problems.is_empty(),
        problems,
        connected: live.is_some(),
        layout,
        video,
    }
}

/// This page wants the NDI picture now: it is live and its layout opens it.
pub fn wants_video(connection: &StageClientSnapshot, now: DateTime<Utc>) -> bool {
    is_live(connection, now) && layout_opens_video(&connection.layout_code)
}

fn is_live(connection: &StageClientSnapshot, now: DateTime<Utc>) -> bool {
    connection.status == StageClientStatus::Connected
        && now.signed_duration_since(connection.last_heartbeat)
            < Duration::seconds(HEARTBEAT_FRESH_SECS)
}

fn judge_video(
    connection: &StageClientSnapshot,
    now: DateTime<Utc>,
    problems: &mut Vec<String>,
) -> VideoVerdict {
    let diag = connection.ndi_video.as_ref();
    let last_frame_age_ms = diag.and_then(|d| d.last_frame_age_ms);
    let frames_decoded = diag.and_then(|d| d.frames_decoded);
    let report_age = connection
        .last_diag_at
        .map(|at| now.signed_duration_since(at));
    let before = problems.len();
    match (diag, report_age) {
        (Some(diag), Some(age)) if age < Duration::seconds(VIDEO_REPORT_FRESH_SECS) => {
            if diag.paused == Some(true) {
                problems.push("video je pozastavené".to_string());
            }
            if diag.cover_visible == Some(true) {
                problems.push("video čaká na signál (krycia vrstva)".to_string());
            }
            match last_frame_age_ms {
                Some(ms) if ms < FRAME_FRESH_MS => {}
                Some(ms) => problems.push(format!(
                    "posledný snímok videa pred {} s",
                    (ms / 1000.0).round()
                )),
                None => problems.push("video zatiaľ neukázalo žiadny snímok".to_string()),
            }
        }
        (Some(_), Some(age)) => {
            problems.push(format!("stránka nehlási video už {} s", age.num_seconds()))
        }
        _ => problems.push("stránka nehlási žiadne video".to_string()),
    }
    VideoVerdict {
        flowing: problems.len() == before,
        last_frame_age_ms,
        frames_decoded,
    }
}

/// Why the TV may be dark, from the launcher's last adb read; `None` while it
/// confirms our stage app in front.
fn launcher_reason(launcher: &LauncherReading<'_>, now: DateTime<Utc>) -> Option<String> {
    let fresh = launcher
        .last_success
        .is_some_and(|at| now.signed_duration_since(at) < Duration::seconds(LAUNCHER_FRESH_SECS));
    if launcher.running && fresh {
        return None;
    }
    let since = match launcher.last_success {
        Some(at) => format!(
            "naposledy pred {} min",
            now.signed_duration_since(at).num_minutes()
        ),
        None => "zatiaľ nikdy".to_string(),
    };
    let error = launcher
        .last_error
        .map(|error| format!(": {error}"))
        .unwrap_or_default();
    Some(format!(
        "TV nepotvrdzuje stage aplikáciu cez adb (vypnutý alebo nedostupný?), {since}{error}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage_client::NdiVideoDiag;
    use uuid::Uuid;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-20T09:00:00Z")
            .map(|at| at.with_timezone(&Utc))
            .unwrap()
    }

    fn page(layout: &str, video: Option<NdiVideoDiag>) -> StageClientSnapshot {
        StageClientSnapshot {
            id: Uuid::nil(),
            layout_code: layout.to_string(),
            last_heartbeat: now() - Duration::seconds(3),
            latency_ms: Some(5),
            status: StageClientStatus::Connected,
            user_agent: None,
            last_diag_at: video.as_ref().map(|_| now() - Duration::seconds(3)),
            ndi_video: video,
        }
    }

    fn playing(last_frame_age_ms: f64) -> NdiVideoDiag {
        NdiVideoDiag {
            paused: Some(false),
            frames_decoded: Some(7805.0),
            last_frame_age_ms: Some(last_frame_age_ms),
            cover_visible: Some(false),
            layout_code: Some("api-ambient".to_string()),
            ..NdiVideoDiag::default()
        }
    }

    fn launcher_ok() -> LauncherReading<'static> {
        LauncherReading {
            running: true,
            last_success: Some(now() - Duration::seconds(10)),
            last_error: None,
        }
    }

    fn reading<'a>(
        connection: Option<&'a StageClientSnapshot>,
        selected: &'a str,
    ) -> DisplayReading<'a> {
        DisplayReading {
            enabled: true,
            bound: true,
            connection,
            selected_layout: selected,
            launcher: launcher_ok(),
            now: now(),
        }
    }

    #[test]
    fn a_connected_page_on_the_selected_video_layout_with_fresh_frames_is_ok() {
        let tv = page("api-ambient", Some(playing(10.0)));
        let verdict = judge_display(&reading(Some(&tv), "api-ambient"));
        assert!(verdict.ok, "{:?}", verdict.problems);
        assert!(verdict.problems.is_empty());
        assert!(verdict.connected);
        assert_eq!(verdict.layout.as_deref(), Some("api-ambient"));
        assert_eq!(
            verdict.video,
            Some(VideoVerdict {
                flowing: true,
                last_frame_age_ms: Some(10.0),
                frames_decoded: Some(7805.0),
            })
        );
    }

    #[test]
    fn a_text_layout_needs_no_video() {
        let tv = page("worship-snv", None);
        let verdict = judge_display(&reading(Some(&tv), "worship-snv"));
        assert!(verdict.ok, "{:?}", verdict.problems);
        assert_eq!(verdict.video, None);
    }

    #[test]
    fn no_connection_is_bad_and_says_what_the_launcher_saw() {
        let mut off = reading(None, "api-ambient");
        off.launcher = LauncherReading {
            running: false,
            last_success: Some(now() - Duration::minutes(63)),
            last_error: Some("device offline"),
        };
        let verdict = judge_display(&off);
        assert!(!verdict.ok);
        assert!(!verdict.connected);
        assert_eq!(verdict.video, None);
        assert_eq!(
            verdict.problems,
            vec![
                "stránka displeja nie je pripojená".to_string(),
                "TV nepotvrdzuje stage aplikáciu cez adb (vypnutý alebo nedostupný?), naposledy pred 63 min: device offline".to_string(),
            ]
        );
    }

    #[test]
    fn a_stale_heartbeat_or_a_reconnecting_page_is_not_connected() {
        let mut stale = page("worship-snv", None);
        stale.last_heartbeat = now() - Duration::seconds(HEARTBEAT_FRESH_SECS);
        let verdict = judge_display(&reading(Some(&stale), "worship-snv"));
        assert!(!verdict.ok);
        assert!(!verdict.connected);
        let mut reconnecting = page("worship-snv", None);
        reconnecting.status = StageClientStatus::Reconnecting;
        let verdict = judge_display(&reading(Some(&reconnecting), "worship-snv"));
        assert!(!verdict.connected);
        assert_eq!(
            verdict.problems,
            vec!["stránka displeja nie je pripojená".to_string()]
        );
    }

    #[test]
    fn another_layout_than_the_selected_one_is_bad() {
        let tv = page("worship-snv", None);
        let verdict = judge_display(&reading(Some(&tv), "bible"));
        assert!(!verdict.ok);
        assert!(verdict.connected);
        assert_eq!(
            verdict.problems,
            vec!["ukazuje layout worship-snv, zvolený je bible".to_string()]
        );
    }

    #[test]
    fn video_that_stopped_paused_waits_or_never_played_is_bad() {
        let cases = [
            (
                Some(playing(FRAME_FRESH_MS)),
                "posledný snímok videa pred 3 s",
            ),
            (
                Some(NdiVideoDiag {
                    paused: Some(true),
                    ..playing(10.0)
                }),
                "video je pozastavené",
            ),
            (
                Some(NdiVideoDiag {
                    cover_visible: Some(true),
                    ..playing(10.0)
                }),
                "video čaká na signál (krycia vrstva)",
            ),
            (
                Some(NdiVideoDiag {
                    last_frame_age_ms: None,
                    ..playing(10.0)
                }),
                "video zatiaľ neukázalo žiadny snímok",
            ),
            (None, "stránka nehlási žiadne video"),
        ];
        for (diag, problem) in cases {
            let tv = page("ndi-fullscreen", diag);
            let verdict = judge_display(&reading(Some(&tv), "ndi-fullscreen"));
            assert!(!verdict.ok, "{problem}");
            assert_eq!(verdict.problems, vec![problem.to_string()]);
            assert_eq!(verdict.video.map(|video| video.flowing), Some(false));
        }
    }

    #[test]
    fn an_old_video_report_is_not_trusted() {
        let mut tv = page("api-ambient", Some(playing(10.0)));
        tv.last_diag_at = Some(now() - Duration::seconds(VIDEO_REPORT_FRESH_SECS));
        let verdict = judge_display(&reading(Some(&tv), "api-ambient"));
        assert_eq!(
            verdict.problems,
            vec!["stránka nehlási video už 20 s".to_string()]
        );
    }

    #[test]
    fn a_disabled_or_unbound_row_is_bad() {
        let idle = LauncherReading {
            running: false,
            last_success: None,
            last_error: None,
        };
        let mut unbound = reading(None, "worship-snv");
        unbound.bound = false;
        unbound.launcher = idle;
        assert_eq!(
            judge_display(&unbound).problems,
            vec![
                "k displeju sa ešte nespárovala žiadna stránka".to_string(),
                "TV nepotvrdzuje stage aplikáciu cez adb (vypnutý alebo nedostupný?), zatiaľ nikdy"
                    .to_string(),
            ]
        );
        // The launcher never dials a disabled row, so its adb line says nothing.
        let mut disabled = unbound;
        disabled.enabled = false;
        assert_eq!(
            judge_display(&disabled).problems,
            vec![
                "displej je vypnutý v Nastaveniach Presentera".to_string(),
                "k displeju sa ešte nespárovala žiadna stránka".to_string(),
            ]
        );
    }

    #[test]
    fn a_working_page_is_ok_even_when_adb_is_flaky() {
        let tv = page("worship-snv", None);
        let mut flaky = reading(Some(&tv), "worship-snv");
        flaky.launcher = LauncherReading {
            running: false,
            last_success: Some(now() - Duration::minutes(5)),
            last_error: Some("device offline"),
        };
        assert!(judge_display(&flaky).ok);
    }

    #[test]
    fn only_the_full_screen_video_layouts_show_video() {
        assert!(layout_shows_video("ndi-fullscreen"));
        assert!(layout_shows_video("api-ambient"));
        for code in [
            "worship-snv",
            "worship-pp",
            "api",
            "bible",
            "camera-crew",
            "",
        ] {
            assert!(!layout_shows_video(code), "{code}");
        }
    }

    #[test]
    fn a_page_wants_the_picture_while_it_is_live_on_a_layout_that_opens_it() {
        for code in ["ndi-fullscreen", "api-ambient", "api", "timer"] {
            assert!(wants_video(&page(code, None), now()), "{code}");
        }
        for code in ["worship-snv", "worship-pp", "bible", "preach", "fulltext"] {
            assert!(!wants_video(&page(code, None), now()), "{code}");
        }
        let gone = StageClientSnapshot {
            last_heartbeat: now() - Duration::seconds(HEARTBEAT_FRESH_SECS),
            ..page("ndi-fullscreen", None)
        };
        assert!(!wants_video(&gone, now()), "a TV switched off");
    }
}
