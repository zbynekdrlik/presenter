//! A site with graphics, on a database in memory and an own folder.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use presenter_api::stream::nameplates::PlateText;
use presenter_api::stream::outputs::NewOutput;
use presenter_api::stream::scenes::NewScene;
use presenter_core::{LiveEvent, SceneKind, StreamElementProps};
use presenter_kit::Env;
use presenter_library::Songbook;
use presenter_persistence::Repository;
use presenter_program::{NowPlaying, Program};
use tokio::sync::watch;

use crate::{Graphics, GraphicsConfig};

pub(crate) struct Site {
    pub(crate) repository: Repository,
    pub(crate) songbook: Songbook,
    pub(crate) program: Program,
    pub(crate) graphics: Graphics,
    pub(crate) folder: tempfile::TempDir,
    told: Arc<Mutex<Vec<LiveEvent>>>,
    slow: Arc<Mutex<u64>>,
}

impl Site {
    pub(crate) async fn new() -> Self {
        Self::with(&[]).await
    }

    pub(crate) async fn with(variables: &[(&str, &str)]) -> Self {
        let told = Arc::new(Mutex::new(Vec::new()));
        let slow = Arc::new(Mutex::new(0_u64));
        let tell = {
            let (told, slow) = (Arc::clone(&told), Arc::clone(&slow));
            Arc::new(move |event| {
                let wait = {
                    let mut slow = slow.lock().expect("slow");
                    *slow = slow.saturating_sub(1);
                    *slow
                };
                if wait > 0 {
                    let wait = Duration::from_millis(30 * wait);
                    // The others go on meanwhile.
                    tokio::task::block_in_place(|| std::thread::sleep(wait));
                }
                told.lock().expect("told").push(event);
            })
        };
        let folder = tempfile::tempdir().expect("a folder");
        let repository = Repository::connect_in_memory().await.expect("database");
        let songbook = Songbook::new(repository.clone(), Arc::new(|_| ()));
        let ableset = watch::channel(NowPlaying::default()).1;
        let program = Program::new(repository.clone(), songbook.clone(), ableset);
        let config = GraphicsConfig::read(&Env::of(variables), folder.path());
        Self {
            graphics: Graphics::new(repository.clone(), tell, program.clone(), &config),
            repository,
            songbook,
            program,
            folder,
            told,
            slow,
        }
    }

    /// The pages are slow to hear of the next `changes`, the first of them the
    /// slowest: whoever tells two at once tells them in the wrong order. For a test
    /// with several threads.
    pub(crate) fn hears_slowly(&self, changes: u64) {
        *self.slow.lock().expect("slow") = changes;
    }

    /// What the open pages were told since the last time, each in a few words.
    pub(crate) fn told(&self) -> Vec<String> {
        let told = std::mem::take(&mut *self.told.lock().expect("told"));
        told.iter().map(in_words).collect()
    }

    pub(crate) async fn output(&self, slug: &str) {
        let new = NewOutput {
            slug: slug.to_string(),
            name: "Test".to_string(),
        };
        self.graphics.outputs.add(new).await.expect("an output");
    }

    /// A new scene of this output, which is made when there is none.
    pub(crate) async fn scene(&self, slug: &str, name: &str, kind: SceneKind) -> i64 {
        if self.graphics.on_air.now(slug).await.is_err() {
            self.output(slug).await;
        }
        let new = NewScene {
            name: name.to_string(),
            kind,
            preset_id: None,
        };
        let scene = self.graphics.scenes.add(slug, new).await;
        scene.expect("a scene").id
    }

    /// In the list of names of this output, which is made when there is none.
    pub(crate) async fn name(&self, slug: &str, name: &str) -> i64 {
        if self.graphics.on_air.now(slug).await.is_err() {
            self.output(slug).await;
        }
        let text = PlateText {
            primary_text: name.to_string(),
            secondary_text: "host".to_string(),
        };
        let plate = self.graphics.nameplates.add(slug, text).await;
        plate.expect("a name").id
    }

    pub(crate) async fn revision(&self, slug: &str) -> u64 {
        let shown = self.graphics.on_air.now(slug).await;
        shown.expect("an output").config_revision
    }

    /// Another server on the same database.
    pub(crate) fn restarted(&self) -> Graphics {
        let config = GraphicsConfig::read(&Env::of(&[]), self.folder.path());
        let (repository, program) = (self.repository.clone(), self.program.clone());
        Graphics::new(repository, Arc::new(|_| ()), program, &config)
    }

    pub(crate) async fn element(&self, scene: i64, props: StreamElementProps) -> i64 {
        let element = self.graphics.scenes.add_element(scene, props).await;
        element.expect("an element").id
    }
}

pub(crate) fn in_words(event: &LiveEvent) -> String {
    match event {
        LiveEvent::StreamConfigChanged {
            output,
            config_revision,
        } => format!("{output}: scenes {config_revision}"),
        LiveEvent::StreamState {
            output,
            active_scene_id,
            active_overlay_ids,
            ..
        } => {
            let base = active_scene_id.map_or("none".to_string(), |id| id.to_string());
            format!("{output}: shows {base} {active_overlay_ids:?}")
        }
        LiveEvent::StreamNameplate { output, active } => {
            let name = active.as_ref().map_or("none", |name| &name.primary);
            format!("{output}: name {name}")
        }
        LiveEvent::StreamNameplatesChanged { output } => format!("{output}: list of names"),
        LiveEvent::StreamPresetsChanged { active_preset_id } => {
            let active = active_preset_id.expect("a preset on air");
            format!("presets, {active} is on air")
        }
        other => panic!("not about the graphics: {other:?}"),
    }
}
