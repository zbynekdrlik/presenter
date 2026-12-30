use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::oneshot;

use super::JobBoard;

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

#[tokio::test]
async fn a_job_that_ends_or_begins_during_a_read_is_known_to_it() {
    let board = JobBoard::new(2);
    let ending = board.decide().await.hold("talk");
    let watch = board.watch();
    drop(ending);
    assert!(watch.has_job("talk"));
    assert!(!board.watch().has_job("talk"), "the next read knows better");
    assert!(!watch.has_job("article:a1"));
    let _begun = board.decide().await.hold("article:a1");
    assert!(watch.has_job("article:a1"));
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
