//! The stream graphics (#718, ADR 0009): what the outputs for OBS show over the
//! picture. The outputs with their scenes and elements, which of them are on air,
//! the names of guests, the presets, and the files that the elements draw:
//! pictures, fonts, and the films, photographs and songs that Playback plays.
//!
//! This is the one place that changes any of it (#1142). A change is stored
//! whole or not at all, and the open pages are told of one change after another
//! ([`changes::Changes`]), so what they were told last is what the database has.

mod assets;
mod changes;
mod drive;
mod files;
#[cfg(test)]
mod fixture;
mod fonts;
mod kinds;
mod nameplates;
mod on_air;
mod outputs;
mod playback;
mod presets;
mod scenes;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use presenter_core::{LiveEvent, Tell};
use presenter_kit::Env;
use presenter_persistence::Repository;
use presenter_program::Program;

pub use assets::{Assets, Picture};
#[cfg(any(test, feature = "test-helpers"))]
pub use fonts::test_fonts;
pub use fonts::Fonts;
pub use nameplates::{Nameplates, Plate};
pub use on_air::OnAir;
pub use outputs::Outputs;
#[cfg(any(test, feature = "test-helpers"))]
pub use playback::stand_in::StandIn;
pub use playback::{Mirrored, Playback, Version};
pub use presets::Presets;
pub use scenes::Scenes;

/// The output that Companion's buttons act on. It cannot be deleted.
pub const COMPANIONS_OUTPUT: &str = "stream";

/// Read once, at start.
#[derive(Clone)]
pub struct GraphicsConfig {
    /// Of the pictures; the fonts and the mirror of Drive have theirs in it.
    folder: PathBuf,
    playback: playback::PlaybackConfig,
}

impl GraphicsConfig {
    /// `beside` is the folder of the database.
    #[must_use]
    pub fn read(env: &Env, beside: &Path) -> Self {
        let folder = env.path("PRESENTER_STREAM_ASSETS_DIR");
        Self {
            folder: folder.unwrap_or_else(|| beside.join("stream-assets")),
            playback: playback::PlaybackConfig::read(env),
        }
    }
}

#[derive(Clone)]
pub struct Graphics {
    pub outputs: Outputs,
    pub scenes: Scenes,
    pub presets: Presets,
    pub on_air: OnAir,
    pub nameplates: Nameplates,
    pub assets: Assets,
    pub fonts: Fonts,
    pub playback: Playback,
    changes: changes::Changes,
}

impl Graphics {
    #[must_use]
    pub fn new(
        repository: Repository,
        tell: Tell,
        program: Program,
        config: &GraphicsConfig,
    ) -> Self {
        let changes = changes::Changes::new(tell);
        let nameplates = Nameplates::new(repository.clone(), program, changes.clone());
        let folder = &config.folder;
        let playback = Playback::new(
            repository.clone(),
            folder.join("playback"),
            &config.playback,
        );
        Self {
            outputs: Outputs::new(repository.clone(), changes.clone(), nameplates.clone()),
            scenes: Scenes::new(repository.clone(), changes.clone(), playback.clone()),
            presets: Presets::new(repository.clone(), changes.clone()),
            on_air: OnAir::new(repository.clone(), changes.clone()),
            nameplates,
            assets: Assets::new(repository.clone(), folder.clone()),
            fonts: Fonts::new(repository, folder.join("fonts")),
            playback,
            changes,
        }
    }

    /// Its work beside the requests, for as long as the server runs: the folders,
    /// a look at the stored fonts, and the mirror of Drive.
    pub fn start(&self) {
        let (assets, fonts) = (self.assets.clone(), self.fonts.clone());
        tokio::spawn(async move {
            assets.prepare().await;
            fonts.prepare().await;
        });
        let changes = self.changes.follow();
        tokio::spawn(self.playback.clone().keep_mirroring(changes));
    }

    /// What a page that opens now is told: the scenes and the name that each output
    /// has on air. An output that cannot be read is left out.
    pub async fn now(&self) -> Vec<LiveEvent> {
        let outputs = match self.outputs.list().await {
            Ok(outputs) => outputs,
            Err(err) => {
                tracing::warn!(%err, "a page opened and the stream's outputs could not be read");
                return Vec::new();
            }
        };
        let mut told = Vec::new();
        for output in outputs {
            let slug = output.slug;
            match self.on_air.now(&slug).await {
                Ok(shown) => told.push(changes::on_air(&slug, &shown)),
                Err(err) => {
                    tracing::warn!(%err, slug, "a page opened and what is on this output could not be read");
                }
            }
            told.push(nameplates::told(&slug, self.nameplates.on_air(&slug)));
        }
        told
    }
}
