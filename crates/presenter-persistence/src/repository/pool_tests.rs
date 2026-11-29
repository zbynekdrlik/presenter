//! #1010: the in-memory pool of the tests starts no sqlx maintenance task.
//!
//! sqlx 0.8.6 `PoolInner::release` frees the connection's permit BEFORE it
//! adds 1 to `num_idle`. Another thread can take the connection and subtract 1
//! first, so the counter wraps to `usize::MAX`. The maintenance task loops
//! `for _ in 0..pool.num_idle()` without an `.await` (while no connection is
//! due), so one wrapped read pins a worker thread for good. Upstream fixed it
//! in sqlx 0.9.1 (launchbadge/sqlx#4289).

use super::Repository;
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
