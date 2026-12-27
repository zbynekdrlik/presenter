//! #1010 / #1012: no pool of ours starts the sqlx maintenance task.
//!
//! sqlx 0.8.6 `PoolInner::release` frees the connection's permit BEFORE it
//! adds 1 to `num_idle`. Another thread can take the connection and subtract 1
//! first, so the counter wraps to `usize::MAX`. The maintenance task loops
//! `for _ in 0..pool.num_idle()` without an `.await` (while no connection is
//! due), so one wrapped read pins a worker thread for good. Upstream fixed it
//! in sqlx 0.9.1 (launchbadge/sqlx#4289).

use super::{DatabaseSettings, Repository, StoredSetting};
use sea_orm::Database;

#[tokio::test]
async fn the_in_memory_pool_starts_no_maintenance_task() {
    let repo = Repository::connect_in_memory().await.unwrap();
    let options = repo.db.get_sqlite_connection_pool().options();
    // sqlx starts the task for a lifetime OR an idle timeout, and a one-off
    // one for min_connections > 0.
    assert_eq!(options.get_max_lifetime(), None);
    assert_eq!(options.get_idle_timeout(), None);
    assert_eq!(options.get_min_connections(), 0);
}

/// Nothing else differs from a pool sea-orm makes: a longer timeout or more
/// connections would hide a real deadlock.
#[tokio::test]
async fn the_in_memory_pool_keeps_sea_orms_other_options() {
    let repo = Repository::connect_in_memory().await.unwrap();
    let ours = repo.db.get_sqlite_connection_pool().options();
    let plain = Database::connect("sqlite::memory:").await.unwrap();
    let theirs = plain.get_sqlite_connection_pool().options();
    assert_eq!(ours.get_max_connections(), theirs.get_max_connections());
    assert_eq!(ours.get_acquire_timeout(), theirs.get_acquire_timeout());
    assert_eq!(
        ours.get_test_before_acquire(),
        theirs.get_test_before_acquire()
    );
    assert_eq!(ours.get_max_connections(), 1);
}

/// #1012: the production pool (a sqlite file, `Repository::connect`) has the
/// same bug. sea-orm's defaults give it a 30 min lifetime and a 10 min idle
/// timeout, so the maintenance task runs on SNV/PP and can pin a worker.
async fn file_repo() -> (Repository, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "presenter-1012-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let url = format!("sqlite://{}?mode=rwc", dir.join("pool.db").display());
    let repo = Repository::connect(&DatabaseSettings::new(url))
        .await
        .unwrap();
    (repo, dir)
}

#[tokio::test]
async fn the_production_pool_starts_no_maintenance_task() {
    let (repo, dir) = file_repo().await;
    let options = repo.db.get_sqlite_connection_pool().options();
    assert_eq!(options.get_max_lifetime(), None);
    assert_eq!(options.get_idle_timeout(), None);
    assert_eq!(options.get_min_connections(), 0);
    drop(repo);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Only the two timers differ from what sea-orm makes for the same url.
#[tokio::test]
async fn the_production_pool_keeps_sea_orms_other_options() {
    let (repo, dir) = file_repo().await;
    let ours = repo.db.get_sqlite_connection_pool().options();
    let url = format!("sqlite://{}?mode=rwc", dir.join("plain.db").display());
    let plain = Database::connect(url.as_str()).await.unwrap();
    let theirs = plain.get_sqlite_connection_pool().options();
    assert_eq!(ours.get_max_connections(), theirs.get_max_connections());
    assert_eq!(ours.get_acquire_timeout(), theirs.get_acquire_timeout());
    assert_eq!(
        ours.get_test_before_acquire(),
        theirs.get_test_before_acquire()
    );
    assert_eq!(ours.get_max_connections(), 1);
    drop(repo);
    plain.close().await.unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

fn numbered(i: u32) -> StoredSetting<u32> {
    StoredSetting::text(format!("k{i}").leak())
}

/// The file database still works across many concurrent tasks on a
/// multi-threaded runtime with the timers off (the #1010 stall shape).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_production_pool_serves_concurrent_tasks() {
    let (repo, dir) = file_repo().await;
    let mut tasks = tokio::task::JoinSet::new();
    for i in 0..16 {
        let repo = repo.clone();
        tasks.spawn(async move {
            let setting = numbered(i);
            for j in 0..25 {
                repo.store_setting(&setting, &j).await.unwrap();
                repo.setting(&setting).await.unwrap();
            }
        });
    }
    let all = async {
        while let Some(done) = tasks.join_next().await {
            done.unwrap();
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(60), all)
        .await
        .expect("the pool stalled");
    assert_eq!(repo.setting(&numbered(15)).await.unwrap(), Some(24));
    drop(repo);
    std::fs::remove_dir_all(dir).unwrap();
}
