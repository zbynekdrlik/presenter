//! A folder of Drive that is mirrored already, for the tests of the pages' routes.

use std::path::Path;

use chrono::Utc;

use super::manifest::{playable, write_manifest, ItemCopy, Manifest, ManifestItem};
use super::Playback;

pub struct StandIn<'a> {
    pub id: &'a str,
    pub name: &'a str,
    /// One of those that a page plays.
    pub mime: &'a str,
    pub bytes: &'a [u8],
    /// Its copy for a browser without the licensed codecs.
    pub copy: Option<&'a [u8]>,
}

impl StandIn<'_> {
    fn store(&self, dir: &Path) -> std::io::Result<ManifestItem> {
        let (kind, ext) = playable(self.mime).expect("a type that is played");
        let size = |bytes: &[u8]| bytes.len() as u64;
        let item = ManifestItem {
            file_id: self.id.to_string(),
            name: self.name.to_string(),
            mime: self.mime.to_string(),
            kind,
            ext: ext.to_string(),
            size: Some(size(self.bytes)),
            last_modified: None,
            copy: self.copy.map(|copy| ItemCopy::Ready { size: size(copy) }),
            only_copy: false,
            small: None,
            unused_since: None,
        };
        std::fs::write(dir.join(item.file_name()), self.bytes)?;
        if let Some(copy) = self.copy {
            std::fs::write(dir.join(item.copy_name()), copy)?;
        }
        Ok(item)
    }
}

impl Playback {
    /// # Panics
    /// The files cannot be written.
    pub async fn has(&self, folder: &str, files: &[StandIn<'_>]) {
        let dir = self.root.join(folder);
        std::fs::create_dir_all(&dir).expect("a folder");
        let items = files.iter().map(|file| file.store(&dir).expect("a file"));
        let manifest = Manifest {
            folder_id: folder.to_string(),
            items: items.collect(),
            synced_at: Some(Utc::now()),
            ..Manifest::default()
        };
        write_manifest(&dir, &manifest).await.expect("the list");
    }
}
