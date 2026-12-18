//! #1089: the place stories' store.

use super::place_stories::PlaceStoryRow;
use super::Repository;
use chrono::{Duration, Utc};
use presenter_core::bible::place_story::{StoryKey, StoryStatus};

fn article() -> StoryKey {
    StoryKey::Article {
        place_id: "af2161c".to_string(),
    }
}

fn scene() -> StoryKey {
    StoryKey::Scene {
        book: "JOL".to_string(),
        chapter: 3,
    }
}

async fn repo() -> Repository {
    Repository::connect_in_memory()
        .await
        .expect("in-memory repository")
}

#[tokio::test]
async fn a_story_never_asked_for_is_none() {
    let repo = repo().await;

    assert_eq!(repo.place_story(&article()).await.expect("read"), None);
}

#[tokio::test]
async fn begin_keeps_the_stored_body_while_an_update_runs() {
    let repo = repo().await;
    let first = repo.begin_place_story(&article()).await.expect("begin");
    assert_eq!(first.status, StoryStatus::Running);
    assert_eq!(first.body, None);
    repo.finish_place_story(&article(), r#"{"v":1}"#, "model-a", 1)
        .await
        .expect("finish");

    let update = repo.begin_place_story(&article()).await.expect("update");

    assert_eq!(update.status, StoryStatus::Running);
    assert_eq!(update.body.as_deref(), Some(r#"{"v":1}"#));
    assert_eq!(update.model.as_deref(), Some("model-a"));
    assert_eq!(update.prompt_version, Some(1));
    assert!(update.ready_at.is_some());
    repo.finish_place_story(&article(), r#"{"v":2}"#, "model-b", 2)
        .await
        .expect("finish update");
    let ready = repo
        .place_story(&article())
        .await
        .expect("read")
        .expect("row");
    assert_eq!(ready.status, StoryStatus::Ready);
    assert_eq!(ready.body.as_deref(), Some(r#"{"v":2}"#));
    assert_eq!(ready.model.as_deref(), Some("model-b"));
}

#[tokio::test]
async fn a_failed_update_keeps_the_body() {
    let repo = repo().await;
    repo.begin_place_story(&scene()).await.expect("begin");
    repo.finish_place_story(&scene(), r#"{"era":1}"#, "m", 1)
        .await
        .expect("finish");
    repo.begin_place_story(&scene()).await.expect("update");

    repo.fail_place_story(&scene(), "AI zlyhala")
        .await
        .expect("fail");

    let row = repo
        .place_story(&scene())
        .await
        .expect("read")
        .expect("row");
    assert_eq!(row.status, StoryStatus::Failed);
    assert_eq!(row.error.as_deref(), Some("AI zlyhala"));
    assert_eq!(row.body.as_deref(), Some(r#"{"era":1}"#));
    let again = repo.begin_place_story(&scene()).await.expect("again");
    assert_eq!(again.error, None, "a new attempt clears the old error");
}

#[tokio::test]
async fn restart_fails_only_running_rows() {
    let repo = repo().await;
    repo.begin_place_story(&article()).await.expect("begin");
    repo.begin_place_story(&scene()).await.expect("begin");
    repo.finish_place_story(&scene(), "{}", "m", 1)
        .await
        .expect("finish");

    let failed = repo
        .fail_running_place_stories("Prerušil reštart servera — skús znova.")
        .await
        .expect("fail running");

    assert_eq!(failed, 1);
    let cut = repo
        .place_story(&article())
        .await
        .expect("read")
        .expect("row");
    assert_eq!(cut.status, StoryStatus::Failed);
    let kept = repo
        .place_story(&scene())
        .await
        .expect("read")
        .expect("row");
    assert_eq!(kept.status, StoryStatus::Ready);
}

#[tokio::test]
async fn ai_calls_are_counted_since_a_moment() {
    let repo = repo().await;
    let before = (Utc::now() - Duration::seconds(5)).fixed_offset();
    repo.record_place_ai_call(&article()).await.expect("call");
    repo.record_place_ai_call(&article()).await.expect("call");
    repo.record_place_ai_call(&scene()).await.expect("call");

    let since_before = repo
        .count_place_ai_calls_since(before)
        .await
        .expect("count");
    let later = (Utc::now() + Duration::seconds(5)).fixed_offset();
    let since_later = repo.count_place_ai_calls_since(later).await.expect("count");

    assert_eq!(since_before, 3);
    assert_eq!(since_later, 0);
}

/// The cap's day starts at LOCAL midnight (+01:00 in Bratislava); the calls
/// are stored in UTC. Compared as text, a moment written in another offset
/// sorts wrong and the first local hour's calls were missed.
#[tokio::test]
async fn ai_calls_are_counted_from_a_moment_in_any_offset() {
    let repo = repo().await;
    repo.record_place_ai_call(&article()).await.expect("call");
    let east = chrono::FixedOffset::east_opt(5 * 3600).expect("offset");
    let a_minute_ago = (Utc::now() - Duration::minutes(1)).with_timezone(&east);

    let counted = repo
        .count_place_ai_calls_since(a_minute_ago)
        .await
        .expect("count");

    assert_eq!(counted, 1);
}

#[tokio::test]
async fn a_peer_copy_keeps_its_model_and_date() {
    let repo = repo().await;
    let copied = PlaceStoryRow {
        key: article(),
        status: StoryStatus::Ready,
        body: Some(r#"{"sections":[]}"#.to_string()),
        model: Some("google/gemini-3.8-flash".to_string()),
        prompt_version: Some(1),
        ready_at: Some("2026-12-17T09:30:00+00:00".to_string()),
        started_at: "2026-12-17T09:29:00+00:00".to_string(),
        error: None,
    };

    repo.store_copied_place_story(&article(), &copied)
        .await
        .expect("copy");

    let row = repo
        .place_story(&article())
        .await
        .expect("read")
        .expect("row");
    assert_eq!(row.status, StoryStatus::Ready);
    assert_eq!(row.body, copied.body);
    assert_eq!(row.model, copied.model);
    assert_eq!(row.ready_at.as_deref(), Some("2026-12-17T09:30:00+00:00"));
}
