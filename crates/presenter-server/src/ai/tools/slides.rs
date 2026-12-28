//! Presentation-slide editing and stage-trigger tools.

use super::{str_field, uuid_field};
use crate::state::AppState;
use presenter_api::library::slides::SlideTexts;
use presenter_core::{PresentationId, SlideId};
use presenter_library::Edit;
use serde_json::{json, Value};
use uuid::Uuid;

fn texts(args: &Value) -> anyhow::Result<SlideTexts> {
    let text = |name: &str| args[name].as_str().map(String::from);
    Ok(SlideTexts {
        main: str_field(args, "main")?,
        translation: text("translation").unwrap_or_default(),
        stage: text("stage").unwrap_or_default(),
        group: text("group"),
    })
}

pub(super) async fn add_slide(args: &Value, state: &AppState) -> anyhow::Result<(String, String)> {
    let pres_id = PresentationId::from_uuid(uuid_field(args, "presentation_id")?);
    let at = args["position"].as_u64();
    let edit = Edit::Add {
        at: at.map(|at| u32::try_from(at).unwrap_or(u32::MAX)),
        texts: texts(args)?,
    };
    let slides = state.edit_song(pres_id, edit).await?;
    let preview = format!("Added slide (now {} total)", slides.len());
    Ok((
        json!({"ok": true, "slide_count": slides.len()}).to_string(),
        preview,
    ))
}

pub(super) async fn update_slide(
    args: &Value,
    state: &AppState,
) -> anyhow::Result<(String, String)> {
    let pres_id = PresentationId::from_uuid(uuid_field(args, "presentation_id")?);
    let edit = Edit::Write {
        slide: SlideId::from_uuid(uuid_field(args, "slide_id")?),
        texts: texts(args)?,
    };
    state.edit_song(pres_id, edit).await?;
    Ok((json!({"ok": true}).to_string(), "Updated slide".to_string()))
}

pub(super) async fn delete_slide(
    args: &Value,
    state: &AppState,
) -> anyhow::Result<(String, String)> {
    let pres_id = PresentationId::from_uuid(uuid_field(args, "presentation_id")?);
    let slide_id = SlideId::from_uuid(uuid_field(args, "slide_id")?);
    let slides = state.edit_song(pres_id, Edit::Delete(slide_id)).await?;
    let preview = format!("Deleted slide ({} remaining)", slides.len());
    Ok((
        json!({"ok": true, "remaining": slides.len()}).to_string(),
        preview,
    ))
}

pub(super) async fn reorder_slides(
    args: &Value,
    state: &AppState,
) -> anyhow::Result<(String, String)> {
    let pres_id = PresentationId::from_uuid(uuid_field(args, "presentation_id")?);
    let ids: Vec<SlideId> = args["slide_ids"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .filter_map(|s| Uuid::parse_str(s).ok())
                .map(SlideId::from_uuid)
                .collect()
        })
        .unwrap_or_default();
    state.edit_song(pres_id, Edit::Order(ids)).await?;
    Ok((
        json!({"ok": true}).to_string(),
        "Reordered slides".to_string(),
    ))
}

pub(super) async fn trigger_slide(
    args: &Value,
    state: &AppState,
) -> anyhow::Result<(String, String)> {
    let pres_id = PresentationId::from_uuid(uuid_field(args, "presentation_id")?);
    let slide_id = SlideId::from_uuid(uuid_field(args, "slide_id")?);

    // Find the next slide
    let song = state.songbook().songs.read(pres_id).await?;
    let next_slide_id = song.and_then(|song| {
        let slides = song.presentation.slides;
        let pos = slides.iter().position(|s| s.id == slide_id);
        pos.and_then(|i| slides.get(i + 1)).map(|s| s.id)
    });

    state
        .update_stage_state(pres_id, slide_id, next_slide_id, None, None)
        .await?;
    Ok((
        json!({"ok": true}).to_string(),
        "Triggered slide on stage".to_string(),
    ))
}

pub(super) async fn clear_stage(state: &AppState) -> anyhow::Result<(String, String)> {
    state.clear_stage().await?;
    Ok((json!({"ok": true}).to_string(), "Stage cleared".to_string()))
}
