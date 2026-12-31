//! Fonts for the texts (#778): one row and one file per content, deleted only
//! when no text is written in their family.
//!
//! A font that no browser would load is refused; one that was stored earlier is
//! left out of the list, never deleted. Both are said by the same check of its
//! bytes ([`browser_check`]).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, PoisonError};

use anyhow::Context;
use presenter_core::missing;
use presenter_core::stream::StreamFont;
use presenter_kit::{sha256_hex, to_the_end, Refusal};
use presenter_persistence::{NewStreamFont, Repository};
use tokio::sync::Mutex;

use crate::files::Files;

mod browser_check;
mod face;
mod rederive;
#[cfg(any(test, feature = "test-helpers"))]
pub mod test_fonts;
mod weight;

use browser_check::check_browser_loadable;
use face::{ending_of, parse_font_metadata, FontMeta};

#[derive(Clone)]
pub struct Fonts {
    repository: Repository,
    files: Files,
    verdicts: Verdicts,
    /// One change of the fonts after another: a new face moves the weights of the
    /// others of its family.
    turn: Arc<Mutex<()>>,
}

impl Fonts {
    pub(crate) fn new(repository: Repository, folder: PathBuf) -> Self {
        Self {
            repository,
            files: Files::new(folder, &["ttf", "otf"]),
            verdicts: Verdicts::default(),
            turn: Arc::default(),
        }
    }

    /// Once at the start, beside the requests. The weights of what is stored are
    /// derived again (#830), then every face is judged: SNV has 397 of them, and the
    /// page of an output waits two seconds for the first list.
    pub(crate) async fn prepare(&self) {
        {
            // The half of a file that is just being sent stays.
            let _turn = self.turn.lock().await;
            self.files.prepare().await;
        }
        self.rederive_at_the_start().await;
        let started = std::time::Instant::now();
        match self.list().await {
            Ok(fonts) => {
                tracing::info!(fonts = fonts.len(), elapsed = ?started.elapsed(), "stream fonts judged");
            }
            Err(err) => tracing::warn!(%err, "the stream fonts could not be judged at the start"),
        }
    }

    /// Newest first; one that no browser would load, or that lost its file, is left
    /// out.
    pub async fn list(&self) -> anyhow::Result<Vec<StreamFont>> {
        let mut fonts = Vec::new();
        for mut font in self.repository.list_stream_fonts().await? {
            if let Some(verdict) = self.verdict(&font).await.filter(|it| it.loadable) {
                font.style_name = verdict.style_name;
                fonts.push(font);
            }
        }
        Ok(fonts)
    }

    /// `name` is what the file was called where it came from: the last place where
    /// the weight is looked for (#830).
    pub async fn add(
        &self,
        name: Option<String>,
        bytes: impl AsRef<[u8]> + Send + Sync + 'static,
    ) -> anyhow::Result<StreamFont> {
        let fonts = self.clone();
        to_the_end(async move {
            let _turn = fonts.turn.lock().await;
            let bytes = bytes.as_ref();
            let (ending, face) = checked(bytes, name.as_deref().unwrap_or_default())?;
            let sha256 = sha256_hex(bytes);
            // The file before its row: a row always has its file.
            let stored = fonts.files.store(&sha256, ending, bytes).await;
            stored.context("storing a font")?;
            let row = NewStreamFont {
                sha256,
                original_filename: name.unwrap_or_else(|| format!("upload.{ending}")),
                family: face.family,
                weight: face.weight,
                italic: face.italic,
                format: ending.to_string(),
                size_bytes: bytes.len() as i64,
            };
            let mut font = fonts.repository.insert_or_get_stream_font(row).await?;
            fonts.family_is_another(&font.family).await;
            // Its own weight may have moved as well.
            match fonts.repository.get_stream_font(font.id).await {
                Ok(moved) => font = moved,
                Err(err) => {
                    tracing::warn!(%err, font = font.id, "a new font could not be read again")
                }
            }
            font.style_name = face.style_name;
            Ok(font)
        })
        .await
    }

    pub async fn read(&self, id: i64) -> anyhow::Result<(StreamFont, Vec<u8>)> {
        let font = self.repository.get_stream_font(id).await?;
        let bytes = self.files.read(&font.sha256, &font.format).await;
        let bytes = bytes.context("reading a font")?;
        let bytes = bytes.ok_or_else(|| Refusal::not_there(missing::FONT))?;
        Ok((font, bytes))
    }

    /// Refused, with the names of the scenes, while it is the last face of a family
    /// that a text is written in.
    pub async fn delete(&self, id: i64) -> anyhow::Result<()> {
        let fonts = self.clone();
        to_the_end(async move {
            let _turn = fonts.turn.lock().await;
            let font = fonts.repository.get_stream_font(id).await?;
            fonts.repository.delete_stream_font(id).await?;
            // The font is gone also when its file stays: it only takes room.
            if let Err(err) = fonts.files.remove(&font.sha256, &font.format).await {
                tracing::warn!(%err, font = id, sha256 = %font.sha256, "the file of a deleted font stays");
            }
            fonts.family_is_another(&font.family).await;
            Ok(())
        })
        .await
    }

    /// The change that it follows is stored already, so it does not fail it.
    async fn family_is_another(&self, family: &str) {
        if let Err(err) = self.rederive(family).await {
            tracing::warn!(%err, family, "the weights of a font family stay until the next start");
        }
    }

    /// Judged once per content. `None` while its file is missing or cannot be read:
    /// the face is back with its file.
    async fn verdict(&self, font: &StreamFont) -> Option<Verdict> {
        if let Some(verdict) = self.verdicts.of(&font.sha256) {
            return Some(verdict);
        }
        let bytes = self.bytes_of(font).await?;
        let face = parse_font_metadata(&bytes, &font.original_filename).ok();
        Some(self.judge(font, &bytes, face.and_then(|face| face.style_name)))
    }

    async fn bytes_of(&self, font: &StreamFont) -> Option<Vec<u8>> {
        let problem = match self.files.read(&font.sha256, &font.format).await {
            Ok(Some(bytes)) => return Some(bytes),
            Ok(None) => "missing".to_string(),
            Err(err) => format!("unreadable: {err}"),
        };
        // Every list and stylesheet comes here again: one line per font (#484).
        if self.verdicts.is_new_problem(&font.sha256) {
            tracing::warn!(font = font.id, family = %font.family, sha256 = %font.sha256, problem, "the file of a stored font cannot be used: the pages do without it");
        } else {
            tracing::debug!(
                font = font.id,
                problem,
                "the file of a stored font still cannot be used"
            );
        }
        None
    }

    fn judge(&self, font: &StreamFont, bytes: &[u8], style_name: Option<String>) -> Verdict {
        let defect = check_browser_loadable(bytes).err();
        if let Some(defect) = &defect {
            tracing::warn!(font = font.id, family = %font.family, sha256 = %font.sha256, %defect, "browsers would refuse a stored font: the pages do without it");
        }
        let verdict = Verdict {
            loadable: defect.is_none(),
            style_name,
        };
        self.verdicts.keep(&font.sha256, verdict.clone());
        verdict
    }
}

/// The checks of an upload, and what the file says of itself.
fn checked(bytes: &[u8], name: &str) -> Result<(&'static str, FontMeta), Refusal> {
    let ending =
        ending_of(bytes).ok_or_else(|| Refusal::unfit("Písmo musí byť súbor TTF alebo OTF"))?;
    check_browser_loadable(bytes).map_err(|defect| {
        Refusal::unfit("Prehliadače by toto písmo nezobrazili, jeho súbor je chybný")
            .because(defect.to_string())
    })?;
    let face = parse_font_metadata(bytes, name)?;
    if !can_stand_in_a_stylesheet(&face.family) {
        return Err(Refusal::unfit(format!(
            "V názve písma „{}“ sú znaky, ktoré sa použiť nedajú",
            face.family
        )));
    }
    Ok((ending, face))
}

/// The family's name stands between quotes in `/stream/fonts.css`.
fn can_stand_in_a_stylesheet(family: &str) -> bool {
    let ends_the_name = |c: char| r#""\;{}<>"#.contains(c) || c.is_control();
    !family.contains(ends_the_name)
}

/// What the bytes of a stored face say. They never change under their hash.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Verdict {
    loadable: bool,
    style_name: Option<String>,
}

/// By the hash of the content.
#[derive(Clone, Default)]
struct Verdicts(Arc<std::sync::Mutex<Judged>>);

#[derive(Default)]
struct Judged {
    verdicts: HashMap<String, Verdict>,
    /// Whose file could not be read, once told.
    problems: HashSet<String>,
}

impl Verdicts {
    fn of(&self, sha256: &str) -> Option<Verdict> {
        self.judged().verdicts.get(sha256).cloned()
    }

    fn keep(&self, sha256: &str, verdict: Verdict) {
        self.judged().verdicts.insert(sha256.to_string(), verdict);
    }

    fn is_new_problem(&self, sha256: &str) -> bool {
        self.judged().problems.insert(sha256.to_string())
    }

    fn judged(&self) -> std::sync::MutexGuard<'_, Judged> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::test_fonts::{mislabelled, with_names, with_os2_version, GRUPPO_TTF, TYPO_FAMILY};
    use super::*;
    use crate::fixture::Site;
    use presenter_core::stream::{
        ContentTransition, Frame, SceneKind, StreamElementProps, TextAlign, TextStyle,
    };
    use std::time::Duration;

    /// The shape of SNV's font 71: a defect that browsers refuse.
    fn broken() -> Vec<u8> {
        with_os2_version(GRUPPO_TTF, 5)
    }

    /// As it was stored before a check or a rule: with its file, 400 and upright.
    async fn stored(fonts: &Fonts, family: &str, style: &str, bytes: &[u8]) -> StreamFont {
        let sha256 = sha256_hex(bytes);
        fonts.files.store(&sha256, "ttf", bytes).await.unwrap();
        row(fonts, family, style, bytes).await
    }

    async fn row(fonts: &Fonts, family: &str, style: &str, bytes: &[u8]) -> StreamFont {
        let row = NewStreamFont {
            sha256: sha256_hex(bytes),
            original_filename: format!("{family}-{style}.ttf"),
            family: family.to_string(),
            weight: 400,
            italic: false,
            format: "ttf".to_string(),
            size_bytes: bytes.len() as i64,
        };
        fonts
            .repository
            .insert_or_get_stream_font(row)
            .await
            .unwrap()
    }

    /// A mislabelled face stored before #830.
    async fn old_face(fonts: &Fonts, family: &str, style: &str) -> StreamFont {
        stored(fonts, family, style, &mislabelled(family, style)).await
    }

    async fn face(fonts: &Fonts, font: &StreamFont) -> (u16, bool) {
        let row = fonts.repository.get_stream_font(font.id).await.unwrap();
        (row.weight, row.italic)
    }

    async fn listed(fonts: &Fonts) -> Vec<i64> {
        let list = fonts.list().await.unwrap();
        list.into_iter().map(|font| font.id).collect()
    }

    fn refusal(err: &anyhow::Error) -> &Refusal {
        err.downcast_ref().expect("a refusal")
    }

    #[tokio::test]
    async fn a_font_sent_twice_is_one_and_says_its_style() {
        let site = Site::new().await;
        let fonts = &site.graphics.fonts;
        let first = fonts.add(Some("Gruppo.ttf".to_string()), GRUPPO_TTF);
        let first = first.await.unwrap();
        assert_eq!((first.family.as_str(), first.weight), ("Gruppo", 400));
        assert_eq!(first.style_name.as_deref(), Some("Regular"));
        let again = fonts.add(None, GRUPPO_TTF).await.unwrap();
        assert_eq!(again.id, first.id);
        assert_eq!(listed(fonts).await, [first.id]);
        assert_eq!(fonts.read(first.id).await.unwrap().1, GRUPPO_TTF);

        fonts.delete(first.id).await.unwrap();
        assert!(fonts.read(first.id).await.is_err());
        assert_eq!(std::fs::read_dir(fonts.files.folder()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn a_font_that_cannot_be_used_is_refused_with_its_reason() {
        let site = Site::new().await;
        let fonts = &site.graphics.fonts;
        let refused = fonts.add(None, b"wOF2 body".as_slice()).await.unwrap_err();
        assert!(refusal(&refused).words.contains("TTF alebo OTF"));

        let refused = fonts.add(None, broken()).await.unwrap_err();
        let detail = refusal(&refused).detail.as_deref();
        assert!(detail.is_some_and(|why| why.contains("OS/2")), "{detail:?}");

        let named = with_names(GRUPPO_TTF, &[(TYPO_FAMILY, "A\"} body{")]);
        let refused = fonts.add(None, named).await.unwrap_err();
        assert!(refusal(&refused).words.contains("V názve písma"));
        assert!(listed(fonts).await.is_empty());
        assert!(!fonts.files.folder().exists(), "nor is its file kept");
    }

    #[tokio::test]
    async fn the_start_leaves_the_font_that_is_just_being_sent() {
        let site = Site::new().await;
        let fonts = &site.graphics.fonts;
        let half = fonts.files.folder().join(".upload-1234.tmp");
        std::fs::create_dir_all(fonts.files.folder()).unwrap();
        std::fs::write(&half, b"font").unwrap();

        let being_sent = fonts.turn.lock().await;
        let start = fonts.prepare();
        let start = tokio::time::timeout(Duration::from_millis(200), start);
        assert!(start.await.is_err());
        assert!(half.exists());
        drop(being_sent);

        fonts.prepare().await;
        assert!(!half.exists());
    }

    #[tokio::test]
    async fn a_font_that_a_text_is_written_in_stays_with_its_file() {
        let site = Site::new().await;
        let graphics = &site.graphics;
        let font = graphics.fonts.add(None, GRUPPO_TTF).await.unwrap();
        let scene = site.scene("wide", "Clock", SceneKind::Overlay).await;
        let clock = StreamElementProps::Countdown {
            timer_id: 1,
            style: TextStyle {
                font_family: font.family.clone(),
                size_pct: 8.0,
                color: "#ffffff".to_string(),
                weight: 400,
                align: TextAlign::Center,
                line_height: 1.2,
                shadow: None,
                outline: None,
                letter_spacing_em: None,
                uppercase: None,
                italic: None,
            },
            frame: Frame {
                x_pct: 0.0,
                y_pct: 0.0,
                w_pct: 100.0,
                h_pct: 100.0,
            },
            content_transition: ContentTransition::default(),
            r#box: None,
        };
        let element = site.element(scene, clock).await;

        assert!(graphics.fonts.delete(font.id).await.is_err());
        assert_eq!(graphics.fonts.read(font.id).await.unwrap().1, GRUPPO_TTF);

        graphics.scenes.delete_element(element).await.unwrap();
        graphics.fonts.delete(font.id).await.unwrap();
        assert!(graphics.fonts.read(font.id).await.is_err());
    }

    #[tokio::test]
    async fn a_stored_font_is_judged_once_per_content() {
        let site = Site::new().await;
        let fonts = &site.graphics.fonts;
        let font = stored(fonts, "Broken", "Regular", &broken()).await;
        assert!(listed(fonts).await.is_empty(), "browsers would refuse it");

        // Another content under the same hash: only a new process looks again.
        let path = fonts.files.path_of(&font.sha256, "ttf").unwrap();
        std::fs::write(path, GRUPPO_TTF).unwrap();
        assert!(listed(fonts).await.is_empty());
        let next = Fonts::new(site.repository.clone(), fonts.files.folder().into());
        assert_eq!(listed(&next).await, [font.id]);
    }

    #[tokio::test]
    async fn the_start_judges_every_font() {
        let site = Site::new().await;
        let fonts = &site.graphics.fonts;
        let font = stored(fonts, "Broken", "Regular", &broken()).await;
        assert_eq!(fonts.verdicts.of(&font.sha256), None);
        fonts.prepare().await;
        let verdict = fonts.verdicts.of(&font.sha256).expect("a verdict");
        assert!(!verdict.loadable);
    }

    #[tokio::test]
    async fn a_font_without_its_file_is_back_with_it() {
        let site = Site::new().await;
        let fonts = &site.graphics.fonts;
        let bytes = mislabelled("Lost", "Black");
        let font = row(fonts, "Lost", "Black", &bytes).await;
        assert!(listed(fonts).await.is_empty());
        fonts.rederive_all().await.unwrap();
        assert_eq!(face(fonts, &font).await, (400, false), "nothing was read");

        fonts
            .files
            .store(&font.sha256, "ttf", &bytes)
            .await
            .unwrap();
        assert_eq!(listed(fonts).await, [font.id]);
    }

    #[test]
    fn a_problem_is_told_once_per_font() {
        let verdicts = Verdicts::default();
        assert!(verdicts.is_new_problem("aa"));
        assert!(!verdicts.is_new_problem("aa"));
        assert!(verdicts.is_new_problem("bb"));
    }

    #[tokio::test]
    async fn stored_faces_get_the_weight_of_their_style_once() {
        let site = Site::new().await;
        let fonts = &site.graphics.fonts;
        let light = old_face(fonts, "Nexa", "Light").await;
        let regular = old_face(fonts, "Nexa", "Regular").await;
        // Slanted only by its name.
        let slanted = old_face(fonts, "Nexa", "Light Italic").await;

        assert_eq!(fonts.rederive_all().await.unwrap(), 2);
        assert_eq!(face(fonts, &light).await, (300, false));
        assert_eq!(face(fonts, &regular).await, (400, false));
        assert_eq!(face(fonts, &slanted).await, (300, true));
        assert_eq!(fonts.rederive_all().await.unwrap(), 0);
    }

    #[tokio::test]
    async fn heavy_makes_room_for_black_and_comes_back_without_it() {
        let site = Site::new().await;
        let fonts = &site.graphics.fonts;
        // All three at 400, as Nexa has them.
        let xbold = old_face(fonts, "Nexa", "XBold").await;
        let heavy = old_face(fonts, "Nexa", "Heavy").await;
        let black = old_face(fonts, "Nexa", "Black").await;
        fonts.rederive_all().await.unwrap();
        assert_eq!(face(fonts, &xbold).await.0, 800);
        assert_eq!(face(fonts, &heavy).await.0, 850, "800 is XBold's");
        assert_eq!(face(fonts, &black).await.0, 900);

        fonts.delete(black.id).await.unwrap();
        assert_eq!(face(fonts, &heavy).await.0, 900);
    }

    #[tokio::test]
    async fn a_new_face_answers_with_the_weight_it_ended_with() {
        let site = Site::new().await;
        let fonts = &site.graphics.fonts;
        let black = fonts.add(None, mislabelled("Duo", "Black")).await.unwrap();
        assert_eq!(black.weight, 900);
        let heavy = fonts.add(None, mislabelled("Duo", "Heavy")).await.unwrap();
        assert_eq!(heavy.weight, 800, "below Black");
        assert_eq!(heavy.style_name.as_deref(), Some("Heavy"));
    }

    /// Each derives the family from the faces it finds.
    #[tokio::test]
    async fn faces_sent_at_once_end_with_their_own_weights() {
        let site = Site::new().await;
        let fonts = &site.graphics.fonts;
        let (heavy, black, xbold) = tokio::join!(
            fonts.add(None, mislabelled("Trio", "Heavy")),
            fonts.add(None, mislabelled("Trio", "Black")),
            fonts.add(None, mislabelled("Trio", "XBold")),
        );
        assert_eq!(face(fonts, &heavy.unwrap()).await.0, 850);
        assert_eq!(face(fonts, &black.unwrap()).await.0, 900);
        assert_eq!(face(fonts, &xbold.unwrap()).await.0, 800);
    }
}
