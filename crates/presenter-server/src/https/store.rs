//! The files of the local HTTPS listener (#1011), in one private (0700) folder
//! per CA directory and name:
//!
//! - `certificate.pem`: the key AND its chain in ONE file, so a crash can never
//!   leave the key of one certificate next to the chain of another;
//! - `held.pem`: the same for a new certificate that is held back (`keeper`);
//! - `account.json`: the ACME account with its key;
//! - `account.json.refused`: the last account that could not be used;
//! - `attempts.json`: when the CA may be asked for a certificate next;
//! - `renewal-info.json`: when it suggests the renewal.
//!
//! Every file is 0600 from its creation and replaced whole (a temporary file,
//! `fsync`, rename, `fsync` of the folder).

use std::collections::BTreeMap;
use std::fs::{DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use instant_acme::AccountCredentials;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::cert::Certificate;
use super::LOG_TARGET;

const CERTIFICATE_FILE: &str = "certificate.pem";
const HELD_FILE: &str = "held.pem";
const ACCOUNT_FILE: &str = "account.json";
const REFUSED_ACCOUNT_FILE: &str = "account.json.refused";
const ATTEMPTS_FILE: &str = "attempts.json";
const ARI_FILE: &str = "renewal-info.json";
const ONE_REPLACEMENT_IN: Duration = Duration::from_secs(24 * 60 * 60);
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

/// The stored ACME account.
pub(super) enum StoredAccount {
    Missing,
    /// Broken, or of another CA directory.
    Unusable,
    Usable(Box<AccountCredentials>),
}

/// The CA's suggestion when to renew one certificate (RFC 9773). It is stored
/// BEFORE each question to the CA: a question that ends the process is then
/// not repeated by the next one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Ari {
    /// The certificate's id; another one starts anew.
    pub(super) certificate: Option<String>,
    /// Unix seconds of the last question.
    pub(super) checked_at: Option<i64>,
    /// The window (Unix seconds) and the moment chosen in it: it keeps its
    /// moment until the CA changes the window.
    pub(super) window: Option<(i64, i64)>,
    pub(super) chosen: Option<i64>,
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
        self.parse_certificate(CERTIFICATE_FILE, "the stored certificate", name)
    }

    /// The certificate that is held back; as [`Store::certificate`].
    pub(super) fn held(&self, name: &str) -> Result<Option<Certificate>, String> {
        self.parse_certificate(HELD_FILE, "the held certificate", name)
    }

    fn parse_certificate(
        &self,
        file: &str,
        what: &str,
        name: &str,
    ) -> Result<Option<Certificate>, String> {
        match self.read_private(file) {
            Ok(None) => Ok(None),
            Ok(Some(text)) => Certificate::parse(text, name)
                .map(Some)
                .map_err(|reason| format!("{what} is not usable: {reason}")),
            Err(err) => Err(format!("{what} cannot be read: {err}")),
        }
    }

    pub(super) fn save_held(&self, certificate: &Certificate) -> io::Result<()> {
        self.write(HELD_FILE, certificate.pem().as_bytes())
    }

    /// Remove the held one, if there is one.
    pub(super) fn remove_held(&self) -> io::Result<()> {
        match std::fs::remove_file(self.dir.join(HELD_FILE)) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
            _ => {
                self.note_open(HELD_FILE, None);
                Ok(())
            }
        }
    }

    pub(super) fn save_certificate(&self, certificate: &Certificate) -> io::Result<()> {
        self.write(CERTIFICATE_FILE, certificate.pem().as_bytes())
    }

    /// The ACME account of the CA at `directory`.
    pub(super) fn account(&self, directory: &str) -> io::Result<StoredAccount> {
        let Some(text) = self.read_private(ACCOUNT_FILE)? else {
            return Ok(StoredAccount::Missing);
        };
        Ok(
            parse_account(&text, directory).map_or(StoredAccount::Unusable, |account| {
                StoredAccount::Usable(Box::new(account))
            }),
        )
    }

    pub(super) fn save_account(&self, account: &AccountCredentials) -> io::Result<()> {
        self.write(ACCOUNT_FILE, &serde_json::to_vec(account)?)
    }

    /// Put an account that cannot be used aside, so that the next one is new.
    /// At most once a day (the CA limits new accounts): `false` = not now. The
    /// file is kept for a person; its time says when it was put aside.
    pub(super) fn set_account_aside(&self) -> io::Result<bool> {
        let refused = self.dir.join(REFUSED_ACCOUNT_FILE);
        let now = SystemTime::now();
        match std::fs::metadata(&refused).and_then(|meta| meta.modified()) {
            // A time in the future (a clock set back) counts by its distance.
            Ok(at) if distance(at, now) < ONE_REPLACEMENT_IN => return Ok(false),
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
        let account = self.dir.join(ACCOUNT_FILE);
        // The time first: without it the next one would not wait.
        File::options()
            .write(true)
            .open(&account)?
            .set_modified(now)?;
        std::fs::rename(&account, &refused)?;
        File::open(&self.dir)?.sync_all()?;
        Ok(true)
    }

    /// What is known of the CA's renewal window.
    pub(super) fn ari(&self) -> io::Result<Ari> {
        Ok(self.read_json(ARI_FILE)?.unwrap_or_default())
    }

    pub(super) fn save_ari(&self, ari: &Ari) -> io::Result<()> {
        self.write(ARI_FILE, &serde_json::to_vec(ari)?)
    }

    pub(super) fn attempts(&self) -> io::Result<Attempts> {
        Ok(self.read_json(ATTEMPTS_FILE)?.unwrap_or_default())
    }

    pub(super) fn save_attempts(&self, attempts: &Attempts) -> io::Result<()> {
        self.write(ATTEMPTS_FILE, &serde_json::to_vec(attempts)?)
    }

    /// A file that does not parse counts as missing.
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

/// The account in `text`, only when its directory is exactly `directory`:
/// instant-acme uses the stored one, and panics on a bad one. Nothing of the
/// text is logged, it holds the account's key.
fn parse_account(text: &str, directory: &str) -> Option<AccountCredentials> {
    let account: serde_json::Value = serde_json::from_str(text).ok()?;
    let ours = account.get("directory").and_then(|stored| stored.as_str()) == Some(directory);
    // Old libraries stored the CA's URLs instead; ours never does.
    if !ours || account.get("urls").is_some() {
        return None;
    }
    serde_json::from_str(text).ok()
}

fn distance(a: SystemTime, b: SystemTime) -> Duration {
    a.duration_since(b).unwrap_or_else(|err| err.duration())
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
    fn a_broken_account_is_unusable_and_never_in_the_log() {
        let capture = crate::tracing_capture::Capture::install();
        let (_dir, store) = store();
        let account = || store.account("https://ca.example.org/dir").expect("read");
        assert!(matches!(account(), StoredAccount::Missing));
        private_dir(&store.dir).expect("dir");
        let secret = "k".repeat(24);
        std::fs::write(
            store.dir.join(ACCOUNT_FILE),
            format!(r#"{{"id":"x","key_pkcs8":{{"{secret}":1}}}}"#),
        )
        .expect("write");
        // Open to others, so that reading it also logs something.
        let path = store.dir.join(ACCOUNT_FILE);
        std::fs::set_permissions(&path, Permissions::from_mode(0o644)).expect("mode");
        assert!(matches!(account(), StoredAccount::Unusable));
        let events = capture.events(LOG_TARGET);
        assert!(!events.is_empty());
        assert!(!format!("{events:?}").contains(&secret));
    }

    #[test]
    fn an_account_is_put_aside_once_a_day_and_kept() {
        let (_dir, store) = store();
        private_dir(&store.dir).expect("dir");
        let (account, refused) = (
            store.dir.join(ACCOUNT_FILE),
            store.dir.join(REFUSED_ACCOUNT_FILE),
        );
        std::fs::write(&account, "first").expect("write");
        assert!(store.set_account_aside().expect("first"));
        assert!(!account.exists());
        std::fs::write(&account, "second").expect("write");
        assert!(!store.set_account_aside().expect("same day"));
        assert_eq!(std::fs::read_to_string(&account).expect("kept"), "second");
        let age = |hours: u64| {
            let at = SystemTime::now() - Duration::from_secs(hours * 3600);
            let file = File::options().write(true).open(&refused).expect("open");
            file.set_modified(at).expect("time");
        };
        age(23);
        assert!(!store.set_account_aside().expect("23 hours"));
        age(25);
        assert!(store.set_account_aside().expect("the next day"));
        let kept = std::fs::read_to_string(&refused).expect("the latest");
        assert_eq!(kept, "second");
        age(25);
        assert!(store.set_account_aside().is_err(), "there is none");
    }
}
