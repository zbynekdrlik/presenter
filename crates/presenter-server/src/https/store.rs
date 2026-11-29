//! The files of the local HTTPS listener (#1011), in one private (0700) folder
//! per CA directory and name:
//!
//! - `certificate.pem`: the key AND its chain in ONE file, so a crash can never
//!   leave the key of one certificate next to the chain of another;
//! - `account.json`: the ACME account with its key;
//! - `attempts.json`: when the CA may be asked next (no secret in it).
//!
//! Every file is 0600 from its creation and replaced whole (a temporary file,
//! `fsync`, rename, `fsync` of the folder).

use std::collections::BTreeMap;
use std::fs::{DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use instant_acme::AccountCredentials;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::cert::Certificate;
use super::LOG_TARGET;

const CERTIFICATE_FILE: &str = "certificate.pem";
const ACCOUNT_FILE: &str = "account.json";
const ATTEMPTS_FILE: &str = "attempts.json";
const FILE_MODE: u32 = 0o600;
const DIR_MODE: u32 = 0o700;

/// What survives a restart about the attempts. Written BEFORE each attempt as
/// if it had failed: a restart or a crash loop never shortens the wait.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Attempts {
    /// Failed attempts in a row.
    pub(super) failures: u32,
    /// How many of them the CA counted: its schedule goes by these alone, so a
    /// long DNS or network problem never makes its first refusal cost a day.
    pub(super) ca_failures: u32,
    /// Unix seconds: no attempt before this.
    pub(super) not_before: i64,
    /// The last failure (already free of secrets).
    pub(super) last_error: Option<String>,
    /// Unix seconds of the last certificate obtained.
    pub(super) last_success: Option<i64>,
}

#[derive(Clone, Debug)]
pub(super) struct Store {
    dir: PathBuf,
    /// Closes a file to 0600 (a test makes it fail, as for another owner).
    close: fn(&Path) -> io::Result<()>,
    /// Files that stay open to other users (by name), for `/healthz`. Shared by
    /// the clones of this store.
    open_files: Arc<Mutex<BTreeMap<String, String>>>,
}

fn close(path: &Path) -> io::Result<()> {
    std::fs::set_permissions(path, Permissions::from_mode(FILE_MODE))
}

impl Store {
    pub(super) fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            close,
            open_files: Arc::default(),
        }
    }

    /// As for a file of another owner: its mode cannot be changed.
    #[cfg(test)]
    pub(super) fn of_another_owner(mut self) -> Self {
        self.close = |_| Err(io::Error::from(io::ErrorKind::PermissionDenied));
        self
    }

    /// The stored certificate for `name`: `Ok(None)` = there is none, `Err` = a
    /// file that must not be served (unreadable, broken, another name).
    pub(super) fn certificate(&self, name: &str) -> Result<Option<Certificate>, String> {
        match self.read_private(CERTIFICATE_FILE) {
            Ok(None) => Ok(None),
            Ok(Some(text)) => Certificate::parse(text, name)
                .map(Some)
                .map_err(|reason| format!("the stored certificate is not usable: {reason}")),
            Err(err) => Err(format!("the stored certificate cannot be read: {err}")),
        }
    }

    pub(super) fn save_certificate(&self, certificate: &Certificate) -> io::Result<()> {
        self.write(CERTIFICATE_FILE, certificate.pem().as_bytes())
    }

    /// The ACME account; `None` when there is none, or none that parses.
    pub(super) fn account(&self) -> io::Result<Option<AccountCredentials>> {
        self.read_json(ACCOUNT_FILE)
    }

    pub(super) fn save_account(&self, account: &AccountCredentials) -> io::Result<()> {
        self.write(ACCOUNT_FILE, &serde_json::to_vec(account)?)
    }

    /// Forget an account the CA no longer knows.
    pub(super) fn remove_account(&self) -> io::Result<()> {
        std::fs::remove_file(self.dir.join(ACCOUNT_FILE))
    }

    pub(super) fn attempts(&self) -> io::Result<Attempts> {
        Ok(self.read_json(ATTEMPTS_FILE)?.unwrap_or_default())
    }

    pub(super) fn save_attempts(&self, attempts: &Attempts) -> io::Result<()> {
        self.write(ATTEMPTS_FILE, &serde_json::to_vec(attempts)?)
    }

    /// A file that does not parse counts as missing. Serde's own text is never
    /// logged: it can quote a value, and one of them is the account's key.
    fn read_json<T: DeserializeOwned>(&self, file: &str) -> io::Result<Option<T>> {
        let Some(text) = self.read_private(file)? else {
            return Ok(None);
        };
        match serde_json::from_str(&text) {
            Ok(value) => Ok(Some(value)),
            Err(err) => {
                tracing::warn!(
                    target: LOG_TARGET,
                    file,
                    line = err.line(),
                    column = err.column(),
                    "a stored file does not parse: it will be replaced"
                );
                Ok(None)
            }
        }
    }

    /// The files whose mode needs a person, in words.
    pub(super) fn open_files(&self) -> Option<String> {
        let open = self
            .open_files
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let open: Vec<&str> = open.values().map(String::as_str).collect();
        (!open.is_empty()).then(|| open.join("; "))
    }

    /// Note (or clear) that `file` stays open: logged once, until it is closed.
    fn note_open(&self, file: &str, problem: Option<String>) {
        let mut open = self
            .open_files
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let Some(problem) = problem else {
            open.remove(file);
            return;
        };
        if open.insert(file.to_string(), problem.clone()).is_none() {
            tracing::error!(
                target: LOG_TARGET,
                dir = %self.dir.display(),
                problem,
                "a private file is open to other users and cannot be closed: \
                 it is used, its owner and mode need a person"
            );
        }
    }

    /// Close `file` to 0600 when other users could open it. `Some` = it could
    /// not be closed (it has another owner, as after `sudo cp`).
    fn still_open(&self, file: &str) -> Option<String> {
        let path = self.dir.join(file);
        let mode = match mode_of(&path) {
            Ok(mode) if mode & 0o077 == 0 => return None,
            Ok(mode) => mode,
            Err(err) => return Some(format!("the mode of {file} cannot be read: {err}")),
        };
        match (self.close)(&path) {
            Ok(()) => {
                tracing::warn!(
                    target: LOG_TARGET,
                    path = %path.display(),
                    "a private file was open to other users: closed to 0600"
                );
                None
            }
            Err(err) => Some(format!("{file} has mode {mode:04o}, not 0600: {err}")),
        }
    }

    /// A file's text (`None` = no such file). One that other users could open
    /// is closed to 0600. A file that can be read is used even when that fails:
    /// refusing it would take the app away and close nothing.
    fn read_private(&self, file: &str) -> io::Result<Option<String>> {
        let path = self.dir.join(file);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err),
        };
        self.note_open(file, self.still_open(file));
        Ok(Some(text))
    }

    fn write(&self, file: &str, bytes: &[u8]) -> io::Result<()> {
        private_dir(&self.dir)?;
        let temporary = self.dir.join(format!(".{file}.new"));
        // A leftover of an interrupted write goes first: its mode is unknown.
        if let Err(err) = std::fs::remove_file(&temporary) {
            if err.kind() != io::ErrorKind::NotFound {
                return Err(err);
            }
        }
        let mut handle = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(FILE_MODE)
            .open(&temporary)?;
        handle.write_all(bytes)?;
        handle.sync_all()?;
        std::fs::rename(&temporary, self.dir.join(file))?;
        self.note_open(file, None);
        File::open(&self.dir)?.sync_all()
    }
}

/// Create `dir` (and its parents) 0700; an existing `dir` is closed to 0700.
fn private_dir(dir: &Path) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(DIR_MODE)
        .create(dir)?;
    if mode_of(dir)? != DIR_MODE {
        std::fs::set_permissions(dir, Permissions::from_mode(DIR_MODE))?;
    }
    Ok(())
}

fn mode_of(path: &Path) -> io::Result<u32> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{now, TestCa, DAY, NAME};
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().expect("dir");
        let store = Store::new(&dir.path().join("tls").join("ca.example.org"));
        (dir, store)
    }

    fn certificate(ca: &TestCa) -> Certificate {
        Certificate::parse(ca.leaf(&[NAME], now() - DAY, now() + 90 * DAY), NAME).expect("leaf")
    }

    #[test]
    fn the_certificate_and_its_key_are_one_private_file_replaced_whole() {
        let (_dir, store) = store();
        assert!(store.certificate(NAME).expect("no file").is_none());
        let ca = TestCa::new();
        let first = certificate(&ca);
        store.save_certificate(&first).expect("save");
        let path = store.dir.join(CERTIFICATE_FILE);
        assert_eq!(mode_of(&path).expect("mode"), 0o600);
        assert_eq!(mode_of(&store.dir).expect("mode"), 0o700);
        assert_eq!(
            mode_of(store.dir.parent().expect("parent")).expect("mode"),
            0o700
        );
        // A leftover of an interrupted write, open to everybody, is not reused.
        let leftover = store.dir.join(".certificate.pem.new");
        std::fs::write(&leftover, "half").expect("leftover");
        std::fs::set_permissions(&leftover, Permissions::from_mode(0o666)).expect("mode");
        let second = certificate(&ca);
        store.save_certificate(&second).expect("replace");
        assert!(!leftover.exists());
        assert_eq!(mode_of(&path).expect("mode"), 0o600);
        let loaded = store.certificate(NAME).expect("ok").expect("stored");
        assert_eq!(loaded.pem(), second.pem());
        assert_ne!(loaded.pem(), first.pem());
    }

    #[test]
    fn a_failed_write_keeps_the_stored_certificate() {
        let (_dir, store) = store();
        let ca = TestCa::new();
        let first = certificate(&ca);
        store.save_certificate(&first).expect("save");
        // Something that cannot be removed as a file blocks the temporary one.
        std::fs::create_dir(store.dir.join(".certificate.pem.new")).expect("block");
        assert!(store.save_certificate(&certificate(&ca)).is_err());
        let loaded = store.certificate(NAME).expect("ok").expect("stored");
        assert_eq!(loaded.pem(), first.pem());
    }

    #[test]
    fn a_file_open_to_others_is_closed_when_it_is_read() {
        let (_dir, store) = store();
        store
            .save_certificate(&certificate(&TestCa::new()))
            .expect("save");
        let path = store.dir.join(CERTIFICATE_FILE);
        std::fs::set_permissions(&path, Permissions::from_mode(0o644)).expect("open");
        assert!(store.certificate(NAME).expect("ok").is_some());
        assert_eq!(mode_of(&path).expect("mode"), 0o600);
    }

    #[test]
    fn a_bad_stored_certificate_is_an_error_never_served() {
        let (_dir, store) = store();
        store
            .save_certificate(&certificate(&TestCa::new()))
            .expect("save");
        let other = store.certificate("other.example.org").expect_err("name");
        assert!(
            other.ends_with("does not cover other.example.org"),
            "{other}"
        );
        let path = store.dir.join(CERTIFICATE_FILE);
        let text = std::fs::read_to_string(&path).expect("text");
        std::fs::write(&path, &text[..text.len() / 2]).expect("cut");
        let cut = store.certificate(NAME).expect_err("cut");
        assert!(
            cut.starts_with("the stored certificate is not usable"),
            "{cut}"
        );
        std::fs::remove_file(&path).expect("remove");
        std::fs::create_dir(&path).expect("a folder in its place");
        let unreadable = store.certificate(NAME).expect_err("unreadable");
        assert!(unreadable.contains("cannot be read"), "{unreadable}");
    }

    #[test]
    fn the_attempts_survive_and_a_broken_file_counts_as_none() {
        let (_dir, store) = store();
        assert_eq!(store.attempts().expect("none"), Attempts::default());
        let attempts = Attempts {
            failures: 3,
            ca_failures: 1,
            not_before: 1_900_000_000,
            last_error: Some("why".into()),
            last_success: Some(1_800_000_000),
        };
        store.save_attempts(&attempts).expect("save");
        assert_eq!(store.attempts().expect("read"), attempts);
        std::fs::write(store.dir.join(ATTEMPTS_FILE), "{").expect("break");
        assert_eq!(store.attempts().expect("broken"), Attempts::default());
    }

    #[test]
    fn a_broken_account_is_logged_without_its_content() {
        let capture = crate::tracing_capture::Capture::install();
        let (_dir, store) = store();
        assert!(store.account().expect("none").is_none());
        private_dir(&store.dir).expect("dir");
        let secret = "k".repeat(24);
        std::fs::write(
            store.dir.join(ACCOUNT_FILE),
            format!(r#"{{"id":"x","key_pkcs8":{{"{secret}":1}}}}"#),
        )
        .expect("write");
        assert!(store.account().expect("broken").is_none());
        let events = capture.events(LOG_TARGET);
        assert!(
            events
                .iter()
                .any(|event| format!("{event:?}").contains("does not parse")),
            "{events:?}"
        );
        assert!(!format!("{events:?}").contains(&secret));
    }
}
