//! The sync peer's stored stories (#1089, the #1051 pattern: a place is never
//! paid twice, also not by the other site). Before a paid call the site asks
//! its sync peer (`PRESENTER_SYNC_PEER_URL`) the SAME read the sheet makes
//! (`GET /bible/study/places/{id}/article` or `…/scene?book=&chapter=`) and
//! copies a ready answer with its model and date. Any failure (unreachable,
//! slow, nothing stored, a body that is no story) is a miss: the site makes
//! its own.

use std::time::Duration;

use presenter_kit::Peer;
use serde::Deserialize;

/// A ready story the peer holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PeerStory {
    pub(crate) body: serde_json::Value,
    pub(crate) model: Option<String>,
    pub(crate) prompt_version: Option<u32>,
    pub(crate) ready_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PeerView {
    #[serde(default)]
    body: Option<serde_json::Value>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    prompt_version: Option<u32>,
    #[serde(default)]
    ready_at: Option<String>,
}

/// The peer's stored story at `path`, or `None`.
pub(crate) async fn fetch_ready(peer: &Peer, path: &str, timeout: Duration) -> Option<PeerStory> {
    let view: PeerView = peer.ask(path, timeout).await?;
    let body = view.body.filter(|body| body.is_object())?;
    view.ready_at.as_ref()?;
    Some(PeerStory {
        body,
        model: view.model,
        prompt_version: view.prompt_version,
        ready_at: view.ready_at,
    })
}
