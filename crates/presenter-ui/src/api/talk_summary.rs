//! The talk summaries of the Study page (#1080): `GET|POST
//! /study/talk-summaries` and `GET /study/talk-summaries/{id}`. The wire types
//! are the server's own (`presenter_core::talk_summary`).

use presenter_core::talk_summary::{TalkSummary, TalkSummaryList, TalkSummaryRequest};

use super::{get_json_detail, post_json_refusal, ApiError};

const PATH: &str = "/study/talk-summaries";

pub async fn list() -> Result<TalkSummaryList, ApiError> {
    get_json_detail(PATH).await
}

pub async fn one(id: i64) -> Result<TalkSummary, ApiError> {
    get_json_detail(&format!("{PATH}/{id}")).await
}

/// Start a summary of `url` (or get the stored one of that video unless
/// `again`); a refusal carries the server's Slovak sentence.
pub async fn start(url: &str, again: bool) -> Result<TalkSummary, ApiError> {
    let body = TalkSummaryRequest {
        url: url.to_string(),
        again,
    };
    post_json_refusal(PATH, &body).await
}
