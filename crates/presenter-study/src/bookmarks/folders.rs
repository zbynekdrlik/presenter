//! Bookmark folders (#952, owner 2026-11-20: "viacej zalozkovych zloziek, ktore si
//! mozem samostatne vyberat"; folders, not tags). The default folder "Kde som
//! skončil" is no row: it is the list of bookmarks with no folder. The reader's
//! own folders sit beside it, each its own newest-first list; a folder is renamed
//! in place and deleted WITH its bookmarks (the owner's choice, the page asks
//! first).
//!
//! The repository refuses a name in use and another reader's folder.

use presenter_api::study::bookmarks::{Folder, Folders};
use presenter_kit::Refusal;
use presenter_persistence::StudyBookmarkFolderRecord;

use super::{Bookmarks, LOG_TARGET};

/// The default folder's name, reserved: no own folder may take it.
const DEFAULT_FOLDER_NAME: &str = "Kde som skončil";
/// The longest folder name, in characters (a chip on a phone).
const MAX_FOLDER_NAME_CHARS: usize = 40;
/// The most folders one reader keeps.
const MAX_FOLDERS: usize = 30;

fn read_row(row: StudyBookmarkFolderRecord) -> Folder {
    Folder {
        id: row.id,
        name: row.name,
        // A COUNT(*) is never negative.
        count: usize::try_from(row.count).unwrap_or(0),
    }
}

/// The trimmed folder name, or the refusal.
fn check_folder_name(name: &str) -> Result<String, Refusal> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Refusal::unfit("Priečinok potrebuje názov"));
    }
    if name.chars().count() > MAX_FOLDER_NAME_CHARS {
        return Err(Refusal::unfit(format!(
            "Názov priečinka môže mať najviac {MAX_FOLDER_NAME_CHARS} znakov"
        )));
    }
    if name.to_lowercase() == DEFAULT_FOLDER_NAME.to_lowercase() {
        return Err(Refusal::unfit(format!(
            "„{DEFAULT_FOLDER_NAME}“ je predvolený priečinok — zvoľ iný názov"
        )));
    }
    Ok(name.to_string())
}

impl Bookmarks {
    pub async fn folders(&self, owner: Option<&str>) -> anyhow::Result<Folders> {
        let folders = self.repository.list_study_bookmark_folders(owner).await?;
        Ok(Folders {
            default_count: self.repository.count_study_bookmarks(owner, None).await?,
            folders: folders.into_iter().map(read_row).collect(),
        })
    }

    /// A new folder at the end of the reader's list.
    pub async fn add_folder(&self, owner: Option<&str>, name: &str) -> anyhow::Result<Folder> {
        let name = check_folder_name(name)?;
        if self
            .repository
            .list_study_bookmark_folders(owner)
            .await?
            .len()
            >= MAX_FOLDERS
        {
            return Err(Refusal::unfit(format!(
                "Priečinkov môže byť najviac {MAX_FOLDERS} — niektorý zmaž"
            ))
            .into());
        }
        let row = self
            .repository
            .insert_study_bookmark_folder(owner, &name)
            .await?;
        log_folder("create", owner, &row);
        Ok(read_row(row))
    }

    pub async fn rename_folder(
        &self,
        owner: Option<&str>,
        id: i64,
        name: &str,
    ) -> anyhow::Result<Folder> {
        let name = check_folder_name(name)?;
        let row = self
            .repository
            .rename_study_bookmark_folder(owner, id, &name)
            .await?;
        log_folder("rename", owner, &row);
        Ok(read_row(row))
    }

    /// Deletes the folder and its bookmarks; answers the folder as it was
    /// (its `count` = the bookmarks gone with it).
    pub async fn delete_folder(&self, owner: Option<&str>, id: i64) -> anyhow::Result<Folder> {
        let row = self
            .repository
            .delete_study_bookmark_folder(owner, id)
            .await?;
        log_folder("delete", owner, &row);
        Ok(read_row(row))
    }

    /// The folders in a new order, the whole list (a stale set is 409).
    pub async fn order_folders(&self, owner: Option<&str>, ids: &[i64]) -> anyhow::Result<()> {
        self.repository
            .reorder_study_bookmark_folders(owner, ids)
            .await?;
        tracing::info!(
            target: LOG_TARGET,
            op = "folder-reorder",
            owner = ?owner.unwrap_or("-"),
            ids = ?ids,
            "study bookmark folder write"
        );
        Ok(())
    }
}

/// One INFO line per folder write. The owner and the name are client input: quoted.
fn log_folder(op: &str, owner: Option<&str>, row: &StudyBookmarkFolderRecord) {
    tracing::info!(
        target: LOG_TARGET,
        op,
        id = row.id,
        owner = ?owner.unwrap_or("-"),
        name = ?row.name,
        bookmarks = row.count,
        "study bookmark folder write"
    );
}

#[cfg(test)]
mod tests;
