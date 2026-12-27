use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::oneshot;

use super::{every, ticker, ticker_after, JobBoard};

#[tokio::test]
async fn a_key_is_live_until_its_job_ends() {
    let board = JobBoard::new(1);
    let (end, ended) = oneshot::channel::<()>();
    let job = board.decide().await.hold("article:a1");
    assert!(board.is_live("article:a1"));
    assert!(!board.is_live("article:a2"));
    let task = job.run(async move { ended.await.is_ok() });
    assert!(board.is_live("article:a1"));
    end.send(()).unwrap();
    assert!(task.await.unwrap());
    assert!(!board.is_live("article:a1"));
}

/// The row could not be written, so the work never starts.
#[tokio::test]
async fn a_job_that_never_ran_lets_go() {
    let board = JobBoard::new(1);
    let job = board.decide().await.hold("talk");
    drop(job);
    assert!(!board.is_live("talk"));
}

/// An update begins while the last job of the same story is at its end.
#[tokio::test]
async fn a_key_stays_live_while_any_job_holds_it() {
    let board = JobBoard::new(2);
    let ending = board.decide().await.hold("article:a1");
    let update = board.decide().await.hold("article:a1");
    drop(ending);
    assert!(board.is_live("article:a1"), "the update still holds it");
    drop(update);
    assert!(!board.is_live("article:a1"));
}

#[tokio::test]
async fn an_aborted_job_lets_go() {
    let board = JobBoard::new(1);
    let job = board.decide().await.hold("talk");
    let task = job.run(std::future::pending::<()>());
    tokio::task::yield_now().await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(!board.is_live("talk"));
}

#[tokio::test(start_paused = true)]
async fn only_so_many_jobs_run_at_once() {
    let board = JobBoard::new(2);
    let running = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let mut tasks = Vec::new();
    for n in 0..5 {
        let (running, most) = (running.clone(), most.clone());
        let job = board.decide().await.hold(format!("job {n}"));
        tasks.push(job.run(async move {
            let now = running.fetch_add(1, Ordering::SeqCst) + 1;
            most.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(1)).await;
            running.fetch_sub(1, Ordering::SeqCst);
        }));
    }
    assert!(board.is_live("job 4"), "a waiting job is live too");
    for task in tasks {
        task.await.unwrap();
    }
    assert_eq!(most.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn one_request_decides_at_a_time() {
    let board = JobBoard::new(1);
    let first = board.decide().await;
    let second = tokio::time::timeout(Duration::from_secs(5), board.decide()).await;
    assert!(second.is_err(), "the first one still decides");
    drop(first);
    let third = tokio::time::timeout(Duration::from_secs(5), board.decide()).await;
    assert!(third.is_ok());
}

#[tokio::test(start_paused = true)]
async fn a_late_tick_is_not_followed_by_a_burst() {
    let start = tokio::time::Instant::now();
    let mut tick = ticker(Duration::from_secs(1));
    tick.tick().await;
    assert_eq!(start.elapsed(), Duration::ZERO, "the first one at once");
    tokio::time::sleep(Duration::from_millis(3_500)).await;
    tick.tick().await;
    assert_eq!(start.elapsed().as_millis(), 3_500);
    tick.tick().await;
    assert_eq!(start.elapsed().as_millis(), 4_500);

    let start = tokio::time::Instant::now();
    let mut later = ticker_after(Duration::from_secs(9), Duration::from_secs(1));
    later.tick().await;
    assert_eq!(start.elapsed().as_secs(), 9);
}

#[tokio::test(start_paused = true)]
async fn work_repeats_and_never_overlaps() {
    let runs = Arc::new(AtomicUsize::new(0));
    let counted = runs.clone();
    every(Duration::from_secs(10), move || {
        let counted = counted.clone();
        async move {
            counted.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(15)).await;
        }
    });
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(runs.load(Ordering::SeqCst), 1, "at once");
    tokio::time::sleep(Duration::from_secs(13)).await;
    assert_eq!(runs.load(Ordering::SeqCst), 1, "the first one still runs");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}
