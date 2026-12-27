//! The transcript store: the hub's never-waiting feed, the writer, the seed
//! and the once-per-date retention (#852 C3-persist).

use super::*;
use crate::recorder::RecorderEnv;
use crate::transcript_hub::TranscriptHub;
use chrono::{NaiveDateTime, TimeZone, Utc};
use presenter_core::listen::transcript::{ClosedSentence, HeardWord};
use presenter_core::listen::ws::ListenWsMessage;
use presenter_kit::capture::{quoted, Capture};
use std::sync::Mutex;

fn closed(text: &str) -> ClosedSentence {
    ClosedSentence {
        text: text.to_string(),
        start_ms: 1_000,
        end_ms: 1_900,
        closed_at: Utc
            .with_ymd_and_hms(2026, 11, 22, 9, 30, 5)
            .single()
            .expect("time"),
        language: Some("en".to_string()),
        translation: None,
        words: Vec::new(),
    }
}

fn sentence(id: u64, text: &str) -> TranscriptSentence {
    let closed = closed(text);
    TranscriptSentence {
        id,
        mic_id: "guest".to_string(),
        text: closed.text,
        start_ms: closed.start_ms,
        end_ms: closed.end_ms,
        closed_at: closed.closed_at,
        language: closed.language,
        translation: None,
    }
}

fn kept(id: u64, text: &str) -> KeptSentence {
    KeptSentence {
        sentence: sentence(id, text),
        words: vec![HeardWord {
            text: text.to_string(),
            start_ms: 1_798_398_000_000,
            end_ms: 1_798_398_000_400,
        }],
    }
}

fn day(text: &str) -> NaiveDate {
    text.parse().expect("date")
}

/// A listen service whose local clock the test moves.
fn service_at(now: &str) -> (ListenService, Arc<Mutex<NaiveDateTime>>) {
    let clock = Arc::new(Mutex::new(now.parse::<NaiveDateTime>().expect("time")));
    let read = Arc::clone(&clock);
    let listen = ListenService::for_tests();
    listen.set_recorder_env(RecorderEnv {
        root: std::env::temp_dir().join("presenter-transcript-store-never-written"),
        clock: Arc::new(move || *read.lock().expect("clock")),
        first_pass_delay: Duration::ZERO,
    });
    (listen, clock)
}

/// Records the prune cutoffs and inserts; inserts fail while `fail` is set.
#[derive(Default)]
struct FakeRows {
    cutoffs: Mutex<Vec<NaiveDate>>,
    inserted: Mutex<Vec<(NaiveDate, KeptSentence)>>,
    fail: Mutex<bool>,
    /// What `newest_on` answers.
    today: Vec<TranscriptSentence>,
    /// The highest id of any day.
    max: Option<u64>,
    /// `max_sentence_id` fails.
    max_fails: bool,
}

#[async_trait]
impl TranscriptRows for FakeRows {
    async fn insert(&self, day: NaiveDate, sentences: &[KeptSentence]) -> anyhow::Result<()> {
        if *self.fail.lock().expect("fail") {
            anyhow::bail!("disk full");
        }
        self.inserted
            .lock()
            .expect("inserted")
            .extend(sentences.iter().map(|sentence| (day, sentence.clone())));
        Ok(())
    }

    async fn newest_on(&self, _: NaiveDate, _: u64) -> anyhow::Result<Vec<TranscriptSentence>> {
        Ok(self.today.clone())
    }

    async fn max_sentence_id(&self) -> anyhow::Result<Option<u64>> {
        if self.max_fails {
            anyhow::bail!("database is locked");
        }
        Ok(self.max)
    }

    async fn prune_before(&self, cutoff: NaiveDate) -> anyhow::Result<u64> {
        self.cutoffs.lock().expect("cutoffs").push(cutoff);
        Ok(0)
    }
}

/// Let the writer task run on the paused clock.
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn the_words_go_to_the_store_and_not_to_the_pages() {
    let hub = TranscriptHub::new();
    let (tx, mut rx) = mpsc::channel(2);
    hub.attach_store(StoreFeed::new(tx));
    let (_, mut pages) = hub.subscribe();
    let words = kept(1, "Amen.").words;
    let said = ClosedSentence {
        words: words.clone(),
        ..closed("Amen.")
    };
    let id = hub.push_sentence("guest", said);
    let stored = rx.try_recv().expect("offered to the store");
    assert_eq!((stored.sentence.id, stored.words), (id, words));
    let message = pages.try_recv().expect("sent to the pages");
    let message = serde_json::to_string(&message).expect("json");
    assert!(message.contains("Amen."), "{message}");
    assert!(!message.contains("words"), "{message}");
}

#[tokio::test]
async fn a_full_store_channel_drops_and_counts_but_never_blocks_the_hub() {
    let capture = Capture::install();
    let hub = TranscriptHub::new();
    let (tx, mut rx) = mpsc::channel(2);
    hub.attach_store(StoreFeed::new(tx));
    // no writer reads: every push must still return at once
    let ids: Vec<u64> = (1..=5)
        .map(|n| hub.push_sentence("guest", closed(&format!("s{n}"))))
        .collect();
    assert_eq!(ids, vec![1, 2, 3, 4, 5]);
    assert_eq!(hub.store_dropped(), 3, "rows 3, 4, 5 dropped and counted");
    assert_eq!(rx.try_recv().map(|s| s.sentence.id).ok(), Some(1));
    assert_eq!(rx.try_recv().map(|s| s.sentence.id).ok(), Some(2));
    assert!(rx.try_recv().is_err(), "nothing else was queued");
    let warns = capture.events_with_message("a transcript sentence was not stored");
    assert_eq!(
        warns.len(),
        2,
        "WARN on the 1st and 2nd drop of the streak only"
    );
    let why = quoted("the writer is behind");
    assert_eq!(warns[0].field("why"), Some(why.as_str()));

    let _six = hub.push_sentence("guest", closed("s6"));
    assert_eq!(
        rx.try_recv().map(|s| s.sentence.id).ok(),
        Some(6),
        "room again: stored"
    );
    assert_eq!(
        capture
            .events_with_message("the transcript store takes sentences again")
            .len(),
        1
    );
    assert_eq!(
        hub.snapshot().sentences.len(),
        6,
        "the hub kept every sentence"
    );
}

#[tokio::test]
async fn a_closed_writer_counts_every_offered_row() {
    let hub = TranscriptHub::new();
    let (tx, rx) = mpsc::channel(4);
    hub.attach_store(StoreFeed::new(tx));
    drop(rx);
    let _id = hub.push_sentence("guest", closed("lost"));
    assert_eq!(hub.store_dropped(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_writer_stores_batches_under_the_write_time_local_date_and_ends_with_its_senders() {
    let (listen, clock) = service_at("2026-11-22T10:00:00");
    let rows = Arc::new(FakeRows::default());
    let (tx, rx) = mpsc::channel(STORE_CAPACITY);
    let writer = tokio::spawn(run_writer(
        Arc::clone(&rows) as Arc<dyn TranscriptRows>,
        rx,
        listen,
    ));
    for id in 1..=3 {
        tx.send(kept(id, "today")).await.expect("send");
    }
    settle().await;
    *clock.lock().expect("clock") = "2026-11-23T00:00:01".parse().expect("time");
    tx.send(kept(4, "after midnight")).await.expect("send");
    drop(tx);
    tokio::time::timeout(Duration::from_secs(5), writer)
        .await
        .expect("the writer ends when its sender is gone")
        .expect("no panic");
    let today = |id| (day("2026-11-22"), kept(id, "today"));
    assert_eq!(
        *rows.inserted.lock().expect("inserted"),
        vec![
            today(1),
            today(2),
            today(3),
            (day("2026-11-23"), kept(4, "after midnight")),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn retention_runs_at_start_and_once_per_local_date() {
    let (listen, clock) = service_at("2026-11-22T10:00:00");
    let rows = Arc::new(FakeRows::default());
    let (_tx, rx) = mpsc::channel(STORE_CAPACITY);
    let writer = tokio::spawn(run_writer(
        Arc::clone(&rows) as Arc<dyn TranscriptRows>,
        rx,
        listen,
    ));
    settle().await;
    assert_eq!(
        *rows.cutoffs.lock().expect("cutoffs"),
        vec![day("2026-11-15")],
        "at start: rows of a date more than 7 days back go"
    );
    tokio::time::advance(RETENTION_TICK * 3).await;
    settle().await;
    assert_eq!(
        rows.cutoffs.lock().expect("cutoffs").len(),
        1,
        "same date: once"
    );
    *clock.lock().expect("clock") = "2026-11-23T00:00:30".parse().expect("time");
    tokio::time::advance(RETENTION_TICK).await;
    settle().await;
    assert_eq!(
        *rows.cutoffs.lock().expect("cutoffs"),
        vec![day("2026-11-15"), day("2026-11-16")],
        "the first tick of the new date prunes again"
    );
    writer.abort();
}

#[tokio::test(start_paused = true)]
async fn a_failed_write_loses_the_batch_and_warns_on_power_of_two_failures() {
    let capture = Capture::install();
    let (listen, _clock) = service_at("2026-11-22T10:00:00");
    let rows = Arc::new(FakeRows::default());
    *rows.fail.lock().expect("fail") = true;
    let (tx, rx) = mpsc::channel(STORE_CAPACITY);
    let writer = tokio::spawn(run_writer(
        Arc::clone(&rows) as Arc<dyn TranscriptRows>,
        rx,
        listen,
    ));
    for id in 1..=3 {
        tx.send(kept(id, "x")).await.expect("send");
        settle().await;
    }
    assert_eq!(
        capture
            .events_with_message("transcript sentences could not be stored")
            .len(),
        2,
        "failures 1 and 2 WARN, the 3rd is quiet"
    );
    *rows.fail.lock().expect("fail") = false;
    tx.send(kept(4, "y")).await.expect("send");
    settle().await;
    assert_eq!(
        capture
            .events_with_message("the transcript store writes again")
            .len(),
        1
    );
    let inserted = rows.inserted.lock().expect("inserted").clone();
    assert_eq!(inserted.len(), 1, "the failed batches are not retried");
    let (on, stored) = &inserted[0];
    assert_eq!((*on, stored.sentence.id), (day("2026-11-22"), 4));
    writer.abort();
}

#[tokio::test]
async fn a_seed_keeps_the_newest_kept_sentences_and_never_lowers_the_next_id() {
    let hub = TranscriptHub::new();
    let _first = hub.push_sentence("guest", closed("live"));
    let stored: Vec<_> = (100..100 + SENTENCES_KEPT as u64)
        .map(|id| sentence(id, "stored"))
        .collect();
    hub.seed(stored, 1);
    let sentences = hub.snapshot().sentences;
    assert_eq!(sentences.len(), SENTENCES_KEPT);
    assert_eq!(
        sentences.first().map(|s| s.id),
        Some(101),
        "the oldest stored one went"
    );
    assert_eq!(sentences.last().map(|s| s.text.as_str()), Some("live"));
    assert_eq!(hub.push_sentence("guest", closed("next")), 2);
}

#[tokio::test]
async fn ids_continue_after_the_highest_of_any_day() {
    let (listen, _clock) = service_at("2026-11-22T10:00:00");
    let rows = FakeRows {
        today: vec![sentence(7, "one"), sentence(9, "two")],
        max: Some(50),
        ..FakeRows::default()
    };
    start(&listen, Arc::new(rows)).await;
    let hub = listen.transcripts();
    assert_eq!(hub.push_sentence("guest", closed("three")), 51);
}

#[tokio::test]
async fn a_failed_max_read_still_continues_after_the_seeded_ids() {
    let (listen, _clock) = service_at("2026-11-22T10:00:00");
    let rows = FakeRows {
        today: vec![sentence(7, "one"), sentence(9, "two")],
        max_fails: true,
        ..FakeRows::default()
    };
    start(&listen, Arc::new(rows)).await;
    let hub = listen.transcripts();
    assert_eq!(hub.snapshot().sentences.len(), 2);
    assert_eq!(
        hub.push_sentence("guest", closed("three")),
        10,
        "above every sentence a reader already has"
    );
}

#[tokio::test]
async fn a_reader_connected_before_the_seed_gets_the_seeded_snapshot() {
    let hub = TranscriptHub::new();
    let (before, mut rx) = hub.subscribe();
    assert!(before.sentences.is_empty());
    hub.seed(vec![sentence(4, "stored")], 5);
    let message = rx.try_recv().expect("a message after the seed");
    let ListenWsMessage::Snapshot { snapshot } = message else {
        panic!("expected a snapshot, got {message:?}");
    };
    assert_eq!(snapshot.sentences, vec![sentence(4, "stored")]);
}
