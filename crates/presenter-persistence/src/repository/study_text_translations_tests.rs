//! #1117: the store of texts in Slovak.

use std::collections::BTreeMap;

use super::Repository;
use chrono::{Duration, Utc};

async fn repo() -> Repository {
    Repository::connect_in_memory()
        .await
        .expect("in-memory repository")
}

fn found(source: &str, slovak: &str) -> BTreeMap<String, String> {
    BTreeMap::from([(source.to_string(), slovak.to_string())])
}

#[tokio::test]
async fn a_text_without_an_answer_is_remembered_and_answered_later() {
    let repo = repo().await;
    let texts = ["صوعر".to_string(), "Tel Dan".to_string()];
    assert!(repo
        .text_translations(&texts)
        .await
        .expect("read")
        .is_empty());

    repo.mark_texts_unanswered(&texts[..1]).await.expect("mark");
    let held = repo.text_translations(&texts).await.expect("read");
    assert_eq!(held.len(), 1);
    assert_eq!(held["صوعر"].slovak, None);
    assert!(Utc::now().signed_duration_since(held["صوعر"].at) < Duration::minutes(1));

    repo.store_text_translations(&found("صوعر", "Coar"), Some("m"))
        .await
        .expect("store");
    // An attempt that failed beside it takes nothing away.
    repo.mark_texts_unanswered(&texts).await.expect("mark");
    let held = repo.text_translations(&texts).await.expect("read");
    assert_eq!(held["صوعر"].slovak.as_deref(), Some("Coar"));
    assert_eq!(held["Tel Dan"].slovak, None);
}

#[tokio::test]
async fn nothing_to_store_is_no_error_and_a_call_counts_against_the_day() {
    let repo = repo().await;
    repo.mark_texts_unanswered(&[]).await.expect("mark");
    repo.store_text_translations(&BTreeMap::new(), None)
        .await
        .expect("store");
    repo.record_place_captions_call("af2161c")
        .await
        .expect("call");
    let since = (Utc::now() - Duration::minutes(1)).fixed_offset();
    assert_eq!(
        repo.count_place_ai_calls_since(since).await.expect("count"),
        1
    );
}
