//! Files kept once per content under their sha256 (#708). A name says what is in
//! the file, so it never changes; and nothing of it comes from who sent it: it is
//! a hash the server made and one of the known endings.

use std::io::{Error, ErrorKind, Result};
use std::path::PathBuf;

/// One folder of them.
#[derive(Clone)]
pub(crate) struct Files {
    folder: PathBuf,
    endings: &'static [&'static str],
}

impl Files {
    pub(crate) fn new(folder: PathBuf, endings: &'static [&'static str]) -> Self {
        Self { folder, endings }
    }

    /// `None` for a name that is not a sha256 with a known ending.
    pub(crate) fn path_of(&self, sha256: &str, ending: &str) -> Option<PathBuf> {
        let known = is_valid_sha256(sha256) && self.endings.contains(&ending);
        known.then(|| self.folder.join(format!("{sha256}.{ending}")))
    }

    /// The same content twice is one file.
    pub(crate) async fn store(&self, sha256: &str, ending: &str, bytes: &[u8]) -> Result<()> {
        let path = self.path_of(sha256, ending);
        let path = path.ok_or_else(|| Error::new(ErrorKind::InvalidInput, "not a file's name"))?;
        tokio::fs::create_dir_all(&self.folder).await?;
        if tokio::fs::metadata(&path).await.is_ok() {
            return Ok(());
        }
        // Half a file never has the name of a whole one.
        let half = format!("{HALF}{}{HALF_ENDING}", uuid::Uuid::new_v4());
        let half = self.folder.join(half);
        tokio::fs::write(&half, bytes).await?;
        tokio::fs::rename(&half, &path).await
    }

    /// `None` when there is no such file.
    pub(crate) async fn read(&self, sha256: &str, ending: &str) -> Result<Option<Vec<u8>>> {
        let Some(path) = self.path_of(sha256, ending) else {
            return Ok(None);
        };
        unless_missing(tokio::fs::read(path).await)
    }

    pub(crate) async fn remove(&self, sha256: &str, ending: &str) -> Result<()> {
        let Some(path) = self.path_of(sha256, ending) else {
            return Ok(());
        };
        unless_missing(tokio::fs::remove_file(path).await).map(|_| ())
    }

    /// Make the folder, and take away what a server that was stopped in the middle
    /// of an upload left there. What fails here fails again, with its reason, when
    /// somebody sends a file.
    pub(crate) async fn prepare(&self) {
        tracing::info!(folder = %self.folder.display(), "files of the stream graphics");
        if let Err(err) = self.make_and_sweep().await {
            tracing::warn!(%err, folder = %self.folder.display(), "the folder could not be prepared");
        }
    }

    async fn make_and_sweep(&self) -> Result<()> {
        tokio::fs::create_dir_all(&self.folder).await?;
        let mut entries = tokio::fs::read_dir(&self.folder).await?;
        while let Some(entry) = entries.next_entry().await? {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(HALF) && name.ends_with(HALF_ENDING) {
                unless_missing(tokio::fs::remove_file(entry.path()).await)?;
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn folder(&self) -> &std::path::Path {
        &self.folder
    }
}

const HALF: &str = ".upload-";
const HALF_ENDING: &str = ".tmp";

fn unless_missing<T>(done: Result<T>) -> Result<Option<T>> {
    match done {
        Ok(done) => Ok(Some(done)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn is_valid_sha256(name: &str) -> bool {
    let hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    name.len() == 64 && name.bytes().all(hex)
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_kit::sha256_hex;

    fn files(tmp: &tempfile::TempDir) -> Files {
        Files::new(tmp.path().join("files"), &["png", "jpg"])
    }

    fn names(files: &Files) -> Vec<String> {
        let entries = std::fs::read_dir(files.folder()).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        names.collect()
    }

    #[test]
    fn only_a_hash_with_a_known_ending_is_a_name() {
        let files = Files::new("/srv/files".into(), &["png", "jpg"]);
        let good = "a".repeat(64);
        let path = files.path_of(&good, "png").unwrap();
        assert_eq!(path.parent().unwrap(), std::path::Path::new("/srv/files"));
        for (name, ending) in [
            (good.as_str(), "exe"),
            (good.as_str(), "../png"),
            ("../../etc/passwd", "png"),
            ("", "png"),
            (&"a".repeat(63), "png"),
            (&"a".repeat(65), "png"),
            (&"A".repeat(64), "png"),
        ] {
            assert_eq!(files.path_of(name, ending), None, "{name}.{ending}");
        }
    }

    #[tokio::test]
    async fn the_same_content_is_one_file_until_it_is_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let files = files(&tmp);
        let hash = sha256_hex(b"picture");
        for _ in 0..2 {
            files.store(&hash, "png", b"picture").await.unwrap();
        }
        assert_eq!(names(&files), [format!("{hash}.png")]);
        let read = files.read(&hash, "png").await.unwrap();
        assert_eq!(read.as_deref(), Some(b"picture".as_slice()));

        for _ in 0..2 {
            files.remove(&hash, "png").await.unwrap();
        }
        assert_eq!(files.read(&hash, "png").await.unwrap(), None);
    }

    #[tokio::test]
    async fn half_an_upload_is_taken_away_at_the_start() {
        let tmp = tempfile::tempdir().unwrap();
        let files = files(&tmp);
        files.prepare().await;
        let hash = sha256_hex(b"picture");
        files.store(&hash, "png", b"picture").await.unwrap();
        std::fs::write(files.folder().join(".upload-1234.tmp"), b"pict").unwrap();

        files.prepare().await;

        assert_eq!(names(&files), [format!("{hash}.png")]);
    }
}
