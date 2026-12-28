//! The colours of the groups of slides ("Verse 1", a singer).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use presenter_persistence::Repository;

#[derive(Clone)]
pub struct Colors {
    repository: Repository,
    /// A group's colour never changes, so it is asked for once.
    known: Arc<Mutex<HashMap<String, String>>>,
}

impl Colors {
    pub(crate) fn new(repository: Repository) -> Self {
        Self {
            repository,
            known: Arc::default(),
        }
    }

    fn known(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Those of all the groups there ever were.
    ///
    /// # Errors
    /// The database.
    pub async fn all(&self) -> anyhow::Result<HashMap<String, String>> {
        self.repository.load_all_group_colors().await
    }

    /// The colour of `group`; a new group gets one now. `None` when the database
    /// fails: a slide is shown also without the colour of its group.
    pub async fn of(&self, group: &str) -> Option<String> {
        let known = self.known().get(group).cloned();
        if known.is_some() {
            return known;
        }
        match self.repository.resolve_group_color(group).await {
            Ok(color) => {
                self.known().insert(group.to_string(), color.clone());
                Some(color)
            }
            Err(err) => {
                tracing::warn!(?err, group, "a group of slides has no colour");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::fixture::Site;

    #[tokio::test]
    async fn a_new_group_gets_a_colour_and_keeps_it() {
        let site = Site::empty().await;
        let colors = &site.songbook.colors;
        let color = colors.of("A group nobody had").await.unwrap();
        assert!(color.starts_with('#'), "{color}");
        assert_eq!(colors.of("A group nobody had").await, Some(color.clone()));
        let all = colors.all().await.unwrap();
        assert_eq!(all.get("A group nobody had"), Some(&color));
        assert!(all.len() > 1, "the colours that were there before");
    }
}
