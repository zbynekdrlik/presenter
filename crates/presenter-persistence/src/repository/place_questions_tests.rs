//! #1101: the readers' questions store.

use super::Repository;
use chrono::{Duration, Utc};
use presenter_core::bible::place_story::StoryStatus;

const PLACE: &str = "af2161c";

async fn repo() -> Repository {
    Repository::connect_in_memory()
        .await
        .expect("in-memory repository")
}

#[tokio::test]
async fn a_question_is_answered_kept_taken_out_and_dropped() {
    let repo = repo().await;
    let asked = repo
        .begin_place_question(PLACE, "Kto?", None)
        .await
        .expect("ask");
    assert_eq!(asked.status, StoryStatus::Running);
    // An answer that is not there yet cannot be kept.
    assert!(!repo
        .keep_place_question(PLACE, asked.id, true)
        .await
        .expect("keep"));

    repo.end_place_question(asked.id, Ok("{}"), "m")
        .await
        .expect("end");
    assert!(repo
        .keep_place_question(PLACE, asked.id, true)
        .await
        .expect("keep"));
    let rows = repo.place_questions(PLACE).await.expect("rows");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].kept);
    assert_eq!(rows[0].answer.as_deref(), Some("{}"));

    // What is part of the information is taken out first, never dropped at once.
    assert!(!repo
        .drop_place_question(PLACE, asked.id)
        .await
        .expect("drop"));
    assert!(!repo
        .keep_place_question("other", asked.id, false)
        .await
        .expect("other"));
    assert!(repo
        .keep_place_question(PLACE, asked.id, false)
        .await
        .expect("out"));
    assert!(!repo
        .drop_place_question("other", asked.id)
        .await
        .expect("other"));
    assert!(repo
        .drop_place_question(PLACE, asked.id)
        .await
        .expect("drop"));
    assert!(repo.place_questions(PLACE).await.expect("rows").is_empty());
}

#[tokio::test]
async fn a_question_counts_as_a_paid_call_and_a_restart_fails_it() {
    let repo = repo().await;
    let asked = repo
        .begin_place_question(PLACE, "Kto?", None)
        .await
        .expect("ask");
    let since = (Utc::now() - Duration::minutes(1)).fixed_offset();
    assert_eq!(
        repo.count_place_ai_calls_since(since).await.expect("count"),
        1
    );

    assert_eq!(
        repo.fail_running_place_questions("reštart")
            .await
            .expect("fail"),
        1
    );
    let rows = repo.place_questions(PLACE).await.expect("rows");
    assert_eq!(rows[0].status, StoryStatus::Failed);
    assert_eq!(rows[0].error.as_deref(), Some("reštart"));

    // A job ending after its question was dropped brings nothing back.
    assert!(repo
        .drop_place_question(PLACE, asked.id)
        .await
        .expect("drop"));
    repo.end_place_question(asked.id, Err("x"), "m")
        .await
        .expect("end");
    assert!(repo.place_questions(PLACE).await.expect("rows").is_empty());
}

#[tokio::test]
async fn asking_again_replaces_the_failed_question_never_an_answered_one() {
    let repo = repo().await;
    let ask = |replaces| repo.begin_place_question(PLACE, "Kto?", replaces);
    let failed = ask(None).await.expect("ask");
    repo.end_place_question(failed.id, Err("x"), "m")
        .await
        .expect("end");
    let again = ask(Some(failed.id)).await.expect("again");
    let ids = |rows: Vec<super::PlaceQuestionRow>| rows.iter().map(|r| r.id).collect::<Vec<_>>();
    assert_eq!(
        ids(repo.place_questions(PLACE).await.expect("rows")),
        [again.id]
    );

    repo.end_place_question(again.id, Ok("{}"), "m")
        .await
        .expect("end");
    let third = ask(Some(again.id)).await.expect("third");
    assert_eq!(
        ids(repo.place_questions(PLACE).await.expect("rows")),
        [again.id, third.id]
    );
}
