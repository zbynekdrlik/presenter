use crate::api::call::call;
use crate::api::ApiError;
use crate::state::{save_baseline_to_storage, AppContext};
use leptos::prelude::*;
use presenter_api::bible::wall::{ClearWall, TapAsk};
use presenter_api::devices::ableton::{
    Follow, FollowSong, ReadAbleSet, ReadSongPlayed, SetAbleSet,
};
use presenter_api::stage::ClearStage;
use presenter_core::{AbleSetSettingsDraft, AbleSetStatusSnapshot};

/// Where a copy of the stage preview is mounted (#875 H2). Exactly one copy is
/// mounted at a time: on a phone the header row (`Phone`); on a desktop the
/// bottom of the Piesne lists (`Worship`), the bottom of the Biblia left
/// column (`Bible`), or the header row on every other section (`Header`, the
/// counter and the broom only). The mount points switch with `<Show>`, so a
/// view change or the 768 px crossing never leaves two copies (or two
/// iframes, each its own stage socket).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewPlace {
    Phone,
    Header,
    Worship,
    Bible,
}

impl PreviewPlace {
    fn class(self) -> &'static str {
        match self {
            Self::Phone => "operator__stage-preview operator__stage-preview--phone",
            Self::Header => "operator__stage-preview operator__stage-preview--header",
            Self::Worship => "operator__stage-preview operator__stage-preview--worship",
            Self::Bible => "operator__stage-preview operator__stage-preview--bible",
        }
    }
}

/// The desktop place for a section.
pub fn desktop_place(view: &str) -> PreviewPlace {
    match view {
        "worship" => PreviewPlace::Worship,
        "bible" => PreviewPlace::Bible,
        _ => PreviewPlace::Header,
    }
}

/// The live stage mirror (an iframe, its own stage socket): only under the
/// Piesne lists, never on a phone (#850 §6.6).
pub fn shows_mirror(place: PreviewPlace) -> bool {
    place == PreviewPlace::Worship
}

/// Ableton + Follow: worship only, as before.
pub fn shows_ableset(place: PreviewPlace, view: &str) -> bool {
    place == PreviewPlace::Worship || (place == PreviewPlace::Phone && view == "worship")
}

/// The verse on the wall (#700): the Biblia tab only.
pub fn shows_verse(place: PreviewPlace, view: &str) -> bool {
    place == PreviewPlace::Bible || (place == PreviewPlace::Phone && view == "bible")
}

/// Everything else of Ableton's settings stays as it is.
async fn switch_ableton(enabled: bool) -> Result<AbleSetStatusSnapshot, ApiError> {
    let now = call(ReadAbleSet, (), ()).await?;
    let ask = AbleSetSettingsDraft {
        enabled,
        host: now.host,
        osc_port: now.osc_port,
        http_port: now.http_port,
        library_name: now.library_name,
        song_prefix_length: now.song_prefix_length,
    };
    call(SetAbleSet, (), ask).await?;
    call(ReadSongPlayed, (), ()).await
}

fn say_ableton_refused(ctx: AppContext, err: &ApiError) {
    ctx.show_toast(&format!("Ovládanie z Abletonu sa nepreplo: {err}"), "error");
}

/// Stage preview panel: the counter of stage displays and the broom on every
/// section, plus the live mirror (Piesne) or the verse on the wall (Biblia).
///
/// Under the Piesne lists it is a small LIVE mirror of the real `/stage` output —
/// an `<iframe src="/stage?preview=1">` rendered at full stage resolution and
/// CSS-scaled down into the column's width (#460, #875 H2). It shows EXACTLY what stage
/// displays show: lyrics, Bible, timers AND the NDI/WHEP video — not a
/// text-only reconstruction. The iframe is its own stage WS client, so it
/// auto-updates live; `?preview=1` tags it so the server excludes it from the
/// stage-monitor connection count (see live.rs), and `pointer-events:none`
/// keeps operator clicks from driving the embedded stage.
#[component]
pub fn StagePreview(place: PreviewPlace) -> impl IntoView {
    let ctx = use_ctx!(AppContext);

    // Compute alert state: connected < baseline connected
    let has_alert = move || {
        let baseline = ctx.stage_monitor_baseline.get();
        let conns = ctx.stage_connections.get();
        let connected = conns
            .iter()
            .filter(|c| c.status == presenter_core::StageClientStatus::Connected)
            .count();
        match baseline {
            Some((baseline_connected, _)) => connected < baseline_connected,
            None => false,
        }
    };

    // Handler to reset baseline to current counts
    let on_reset_baseline = {
        let stage_connections = ctx.stage_connections;
        let stage_monitor_baseline = ctx.stage_monitor_baseline;
        move |_| {
            let conns = stage_connections.get_untracked();
            let connected = conns
                .iter()
                .filter(|c| c.status == presenter_core::StageClientStatus::Connected)
                .count();
            let issues = conns
                .iter()
                .filter(|c| c.status != presenter_core::StageClientStatus::Connected)
                .count();
            stage_monitor_baseline.set(Some((connected, issues)));
            save_baseline_to_storage(connected, issues);
        }
    };

    let on_clear = move |_| {
        leptos::task::spawn_local(async move {
            let song = call(ClearStage, (), ()).await;
            if song.is_ok() {
                ctx.stage_snapshot.set(None);
            }
            let verse = call(ClearWall, (), TapAsk::default()).await;
            if verse.is_ok() {
                ctx.active_bible_broadcast.set(None);
            }
            match song.and(verse.map(drop)) {
                Ok(()) => ctx.show_toast("Stena vymazaná", "info"),
                Err(err) => ctx.show_toast(&format!("Stena sa nevymazala: {err}"), "error"),
            }
        });
    };

    let on_ableset_enable = move |_| {
        let on = ctx
            .ableset_status
            .with_untracked(|s| s.as_ref().is_some_and(|s| s.enabled));
        leptos::task::spawn_local(async move {
            match switch_ableton(!on).await {
                Ok(status) => ctx.ableset_status.set(Some(status)),
                Err(err) => say_ableton_refused(ctx, &err),
            }
        });
    };

    let on_ableset_follow = {
        move |_| {
            let followed = ctx
                .ableset_status
                .with_untracked(|s| s.as_ref().is_some_and(|s| s.follow_enabled));
            leptos::task::spawn_local(async move {
                let ask = Follow { enabled: !followed };
                let status = match call(FollowSong, (), ask).await {
                    Ok(status) => status,
                    Err(err) => return say_ableton_refused(ctx, &err),
                };
                let now_following = status.follow_enabled;
                ctx.ableset_status.set(Some(status));
                // Turning Follow ON syncs to the stage at once, in any mode (an
                // explicit operator action; stage events alone never switch
                // songs in Edit mode, #853).
                if now_following {
                    if let Some(snapshot) = ctx.follow_stage.get_value() {
                        crate::components::stage_follow::sync_to_stage(ctx, &snapshot, true);
                        if snapshot.presentation_id.is_some() {
                            super::phone_column::show_slides(ctx.phone_shell);
                        }
                    }
                }
            });
        }
    };

    // #700: the stage-display mirror iframe is worship-only; the bible tab
    // shows the pre-#460 verse preview instead.
    // #850 §6.6: never on a phone — CSS hid it, but the mounted iframe still
    // loaded the whole app (and its stage WS) a second time.
    let is_worship = move || shows_mirror(place) && ctx.view.get() == "worship";

    view! {
        <div
            class=place.class()
            data-role="stage-status"
            data-active=move || {
                let snap = ctx.stage_snapshot.get();
                if snap.as_ref().and_then(|s| s.current_slide_id.as_ref()).is_some() { "true" } else { "false" }
            }
        >
            // #700: the live stage mirror is WORSHIP-ONLY. It is an expensive
            // live stage WS client that can carry NDI video, so on non-worship
            // tabs it is UNMOUNTED (via `<Show>`), not merely hidden — freeing
            // the socket/decoder and keeping it genuinely absent on the bible tab.
            //
            // Live mirror of the real stage output (lyrics / Bible / timer AND
            // video). Full stage resolution, CSS-scaled into the slot; its own
            // stage WS client (auto-updates live). `?preview=1` excludes it from
            // the stage-monitor count; `pointer-events:none` (CSS) and tabindex
            // keep operator clicks/focus from driving the embedded stage (#460).
            <Show when=is_worship fallback=|| ()>
                <div class="operator__stage-iframe-wrap" data-role="stage-preview-frame">
                    <iframe
                        class="operator__stage-iframe"
                        src="/stage?preview=1"
                        title="Náhľad pódia naživo"
                        tabindex="-1"
                        aria-hidden="true"
                        scrolling="no"
                    ></iframe>
                </div>
            </Show>
            // #700: bible-tab verse preview, restored from the pre-#460 design.
            // Shown only on the bible tab (cheap text, so display:none off-tab
            // like the sibling worship actions); reads the active bible broadcast.
            <div
                class="operator__bible-preview"
                data-role="bible-preview"
                style=move || {
                    if ctx.view.with(|v| shows_verse(place, v)) { "" } else { "display:none" }
                }
                data-active=move || {
                    if ctx.active_bible_broadcast.get().is_some() { "true" } else { "false" }
                }
            >
                {move || {
                    match ctx.active_bible_broadcast.get() {
                        Some(broadcast) => {
                            let text = &broadcast.passage.text;
                            let truncated = if text.chars().count() > 100 {
                                let end: String = text.chars().take(100).collect();
                                format!("{end}\u{2026}")
                            } else {
                                text.clone()
                            };
                            let reference = broadcast
                                .reference_label
                                .clone()
                                .unwrap_or_else(|| {
                                    format!(
                                        "{} ({})",
                                        broadcast.passage.reference.to_human_readable(),
                                        broadcast.passage.translation.code
                                    )
                                });
                            leptos::prelude::view! {
                                <span class="operator__bible-preview-text" data-role="bible-preview-text">{truncated}</span>
                                <span class="operator__bible-preview-ref" data-role="bible-preview-ref">{reference}</span>
                            }.into_any()
                        }
                        None => {
                            leptos::prelude::view! {
                                <span class="operator__bible-preview-empty">"Na stene nie je verš"</span>
                            }.into_any()
                        }
                    }
                }}
            </div>
            // Worship-only quick toggles (AbleSet enable + follow). Kept from the
            // old text preview — these are functional controls, not preview text,
            // so they survive the iframe swap. Shown only in worship view.
            <div
                class="operator__stage-preview-actions"
                data-role="worship-preview"
                style=move || {
                    if ctx.view.with(|v| shows_ableset(place, v)) { "" } else { "display:none" }
                }
            >
                <button
                    type="button"
                    class="operator__stage-toggle"
                    data-role="ableset-enable"
                    data-state=move || {
                        if ctx.ableset_status.get().map(|s| s.enabled).unwrap_or(false) { "on" } else { "off" }
                    }
                    aria-pressed=move || {
                        if ctx.ableset_status.get().map(|s| s.enabled).unwrap_or(false) { "true" } else { "false" }
                    }
                    title="Ableton: zapnutý, keď je tlačidlo zvýraznené"
                    on:click=on_ableset_enable
                >
                    "Ableton"
                </button>
                <button
                    type="button"
                    class="operator__stage-toggle"
                    data-role="ableset-follow"
                    data-state=move || {
                        if ctx.ableset_status.get().map(|s| s.follow_enabled).unwrap_or(false) { "on" } else { "off" }
                    }
                    aria-pressed=move || {
                        if ctx.ableset_status.get().map(|s| s.follow_enabled).unwrap_or(false) { "true" } else { "false" }
                    }
                    title="Sledovať pódium: zapnuté, keď je tlačidlo zvýraznené"
                    on:click=on_ableset_follow
                >
                    "Sledovať"
                </button>
            </div>
            <button
                type="button"
                class=move || {
                    let base = "operator__stage-monitor";
                    if has_alert() {
                        format!("{} operator__stage-monitor--alert", base)
                    } else {
                        base.to_string()
                    }
                }
                data-role="stage-monitor"
                data-alert=move || if has_alert() { "true" } else { "false" }
                data-connected=move || {
                    let conns = ctx.stage_connections.get();
                    let connected = conns.iter().filter(|c| c.status == presenter_core::StageClientStatus::Connected).count();
                    connected.to_string()
                }
                data-issues=move || {
                    let conns = ctx.stage_connections.get();
                    let issues = conns.iter().filter(|c| c.status != presenter_core::StageClientStatus::Connected).count();
                    issues.to_string()
                }
                aria-label="Pódiové obrazovky: pripojené / s problémom"
                title="Pódiové obrazovky"
                on:click=on_reset_baseline
            >
                <span data-role="stage-monitor-connected" class="operator__stage-monitor-count operator__stage-monitor-count--connected">
                    {move || {
                        let conns = ctx.stage_connections.get();
                        conns.iter().filter(|c| c.status == presenter_core::StageClientStatus::Connected).count().to_string()
                    }}
                </span>
                <span class="operator__stage-monitor-separator">"/"</span>
                <span data-role="stage-monitor-issues" class="operator__stage-monitor-count operator__stage-monitor-count--issues">
                    {move || {
                        let conns = ctx.stage_connections.get();
                        conns.iter().filter(|c| c.status != presenter_core::StageClientStatus::Connected).count().to_string()
                    }}
                </span>
            </button>
            <button
                type="button"
                class="operator__clear-button"
                data-role="clear-slide"
                aria-label="Vymazať stenu"
                title="Vymazať stenu"
                on:click=on_clear
            >
                "\u{1f9f9}"
            </button>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_desktop_section_has_one_place() {
        assert_eq!(desktop_place("worship"), PreviewPlace::Worship);
        assert_eq!(desktop_place("bible"), PreviewPlace::Bible);
        for view in ["timers", "ai", "menovky", "settings"] {
            assert_eq!(desktop_place(view), PreviewPlace::Header, "{view}");
        }
    }

    #[test]
    fn only_the_piesne_column_mounts_the_mirror() {
        assert!(shows_mirror(PreviewPlace::Worship));
        for place in [
            PreviewPlace::Phone,
            PreviewPlace::Header,
            PreviewPlace::Bible,
        ] {
            assert!(!shows_mirror(place), "{place:?}");
        }
    }

    #[test]
    fn ableset_follows_worship_and_the_verse_follows_bible() {
        assert!(shows_ableset(PreviewPlace::Worship, "worship"));
        assert!(shows_ableset(PreviewPlace::Phone, "worship"));
        assert!(!shows_ableset(PreviewPlace::Phone, "bible"));
        assert!(!shows_ableset(PreviewPlace::Header, "timers"));
        assert!(!shows_ableset(PreviewPlace::Bible, "bible"));
        assert!(shows_verse(PreviewPlace::Bible, "bible"));
        assert!(shows_verse(PreviewPlace::Phone, "bible"));
        assert!(!shows_verse(PreviewPlace::Phone, "worship"));
        assert!(!shows_verse(PreviewPlace::Worship, "worship"));
        assert!(!shows_verse(PreviewPlace::Header, "settings"));
    }
}
