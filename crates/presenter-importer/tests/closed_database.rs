//! An import that ended has closed its database: everything is in the one file,
//! which the browser tests then copy (`importedDatabase` in `support.ts`).

use std::process::Command;

/// SQLite removes the write-ahead log when the last connection closes. An
/// import that only ends races with that, so it is run many times; after the
/// first one the database has its tables and a run takes no time.
#[test]
fn an_ended_import_leaves_no_write_ahead_log() {
    let dir = tempfile::tempdir().unwrap();
    let songs = dir.path().join("no-libraries");
    std::fs::create_dir(&songs).unwrap();
    let database = dir.path().join("songs.db");
    for run in 0..40 {
        let ended = Command::new(env!("CARGO_BIN_EXE_import_propresenter"))
            .arg("--root")
            .arg(&songs)
            .env(
                "PRESENTER_DB_URL",
                format!("sqlite://{}?mode=rwc", database.display()),
            )
            .output()
            .unwrap();
        assert!(ended.status.success(), "{ended:?}");
        assert!(database.exists());
        assert!(
            !dir.path().join("songs.db-wal").exists(),
            "run {run} left its write-ahead log"
        );
    }
}
