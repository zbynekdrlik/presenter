//! Pictures that an element can draw (#708): one row and one file per content,
//! deleted only when no element draws them.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use presenter_core::missing;
use presenter_core::stream::StreamAsset;
use presenter_kit::{sha256_hex, to_the_end, Refusal};
use presenter_persistence::{NewStreamAsset, Repository};
use tokio::sync::Mutex;

use crate::files::Files;

const ENDINGS: &[&str] = &[Kind::Png.ending(), Kind::Jpeg.ending(), Kind::Webp.ending()];

#[derive(Clone)]
pub struct Assets {
    repository: Repository,
    files: Files,
    /// An upload and a deletion of the same picture would leave its row without
    /// its file.
    turn: Arc<Mutex<()>>,
}

/// One picture with its bytes.
pub struct Picture {
    pub asset: StreamAsset,
    /// Of its file, without the dot.
    pub ending: &'static str,
    pub bytes: Vec<u8>,
}

impl Assets {
    pub(crate) fn new(repository: Repository, folder: PathBuf) -> Self {
        Self {
            repository,
            files: Files::new(folder, ENDINGS),
            turn: Arc::default(),
        }
    }

    /// In its turn: the half of a file that is just being sent stays.
    pub(crate) async fn prepare(&self) {
        let _turn = self.turn.lock().await;
        self.files.prepare().await;
    }

    /// Newest first.
    pub async fn list(&self) -> anyhow::Result<Vec<StreamAsset>> {
        self.repository.list_stream_assets().await
    }

    /// `name` is what the file was called where it came from. What it is, its first
    /// bytes say.
    pub async fn add(
        &self,
        name: Option<String>,
        bytes: impl AsRef<[u8]> + Send + Sync + 'static,
    ) -> anyhow::Result<StreamAsset> {
        let assets = self.clone();
        to_the_end(async move {
            let _turn = assets.turn.lock().await;
            let bytes = bytes.as_ref();
            let kind = Kind::of(bytes)
                .ok_or_else(|| Refusal::unfit("Obrázok musí byť PNG, JPEG alebo WebP"))?;
            let sha256 = sha256_hex(bytes);
            // The file before its row: a row always has its file, and a file without
            // a row waits for the next upload of the same picture.
            let stored = assets.files.store(&sha256, kind.ending(), bytes).await;
            stored.context("storing a picture")?;
            let size = size_of(kind, bytes);
            let side = |side: u32| i32::try_from(side).ok();
            let row = NewStreamAsset {
                sha256,
                original_filename: name.unwrap_or_else(|| format!("upload.{}", kind.ending())),
                mime: kind.mime().to_string(),
                size_bytes: bytes.len() as i64,
                width: size.and_then(|(width, _)| side(width)),
                height: size.and_then(|(_, height)| side(height)),
            };
            assets.repository.insert_or_get_stream_asset(row).await
        })
        .await
    }

    pub async fn read(&self, id: i64) -> anyhow::Result<Picture> {
        let asset = self.repository.get_stream_asset(id).await?;
        let gone = || Refusal::not_there(missing::IMAGE);
        let ending = Kind::of_mime(&asset.mime).ok_or_else(gone)?.ending();
        let bytes = self.files.read(&asset.sha256, ending).await;
        let bytes = bytes.context("reading a picture")?.ok_or_else(gone)?;
        Ok(Picture {
            asset,
            ending,
            bytes,
        })
    }

    /// Refused, with the names of the scenes, while an element draws it.
    pub async fn delete(&self, id: i64) -> anyhow::Result<()> {
        let assets = self.clone();
        to_the_end(async move {
            let _turn = assets.turn.lock().await;
            let asset = assets.repository.get_stream_asset(id).await?;
            assets.repository.delete_stream_asset(id).await?;
            let Some(kind) = Kind::of_mime(&asset.mime) else {
                return Ok(());
            };
            // The picture is gone also when its file stays: it only takes room.
            if let Err(err) = assets.files.remove(&asset.sha256, kind.ending()).await {
                tracing::warn!(%err, asset = id, sha256 = %asset.sha256, "the file of a deleted picture stays");
            }
            Ok(())
        })
        .await
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Png,
    Jpeg,
    Webp,
}

impl Kind {
    /// By its first bytes: what a browser says of a file may be wrong.
    fn of(bytes: &[u8]) -> Option<Self> {
        const PNG: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        if bytes.starts_with(&PNG) {
            Some(Self::Png)
        } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(Self::Jpeg)
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            Some(Self::Webp)
        } else {
            None
        }
    }

    fn of_mime(mime: &str) -> Option<Self> {
        let all = [Self::Png, Self::Jpeg, Self::Webp];
        all.into_iter().find(|kind| kind.mime() == mime)
    }

    const fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }

    const fn ending(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }
}

/// Width and height as its header says them, without decoding it. `None` for a
/// header that cannot be read.
fn size_of(kind: Kind, bytes: &[u8]) -> Option<(u32, u32)> {
    match kind {
        Kind::Png => png_dims(bytes),
        Kind::Jpeg => jpeg_dims(bytes),
        Kind::Webp => webp_dims(bytes),
    }
}

fn png_dims(b: &[u8]) -> Option<(u32, u32)> {
    // 8-byte signature, then the IHDR chunk: length(4) + "IHDR"(4) + width(4) +
    // height(4). Width at offset 16, height at 20 (big-endian).
    if b.len() < 24 || &b[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
    let h = u32::from_be_bytes([b[20], b[21], b[22], b[23]]);
    if w == 0 || h == 0 {
        None
    } else {
        Some((w, h))
    }
}

fn jpeg_dims(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 3 < b.len() {
        if b[i] != 0xFF {
            return None; // not aligned on a marker
        }
        let marker = b[i + 1];
        if marker == 0xFF {
            i += 1; // padding fill byte
            continue;
        }
        // Standalone markers carry no length: RSTn (D0-D7), SOI(D8), EOI(D9),
        // TEM(01).
        if (0xD0..=0xD9).contains(&marker) || marker == 0x01 {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if len < 2 {
            return None;
        }
        // SOF markers carry the frame dimensions — all of C0..CF EXCEPT C4
        // (DHT), C8 (JPG) and CC (DAC).
        let is_sof = matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF);
        if is_sof {
            // payload: precision(1) height(2) width(2), starting at i+4.
            if i + 8 >= b.len() {
                return None;
            }
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
            if w == 0 || h == 0 {
                return None;
            }
            return Some((w, h));
        }
        i += 2 + len;
    }
    None
}

fn webp_dims(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 16 {
        return None;
    }
    match &b[12..16] {
        b"VP8 " => {
            // Lossy: frame tag at 20, start code 9d 01 2a at 23..26, then 14-bit
            // width and height (little-endian) at 26 and 28.
            if b.len() < 30 || b[23] != 0x9d || b[24] != 0x01 || b[25] != 0x2a {
                return None;
            }
            let w = (u16::from_le_bytes([b[26], b[27]]) & 0x3FFF) as u32;
            let h = (u16::from_le_bytes([b[28], b[29]]) & 0x3FFF) as u32;
            non_zero(w, h)
        }
        b"VP8L" => {
            // Lossless: signature 0x2f at 20, then 14-bit (width-1) and
            // (height-1) packed little-endian.
            if b.len() < 25 || b[20] != 0x2f {
                return None;
            }
            let bits = u32::from_le_bytes([b[21], b[22], b[23], b[24]]);
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            non_zero(w, h)
        }
        b"VP8X" => {
            // Extended: canvas (width-1) as 3 bytes LE at 24, (height-1) at 27.
            if b.len() < 30 {
                return None;
            }
            let w = (u32::from(b[24]) | (u32::from(b[25]) << 8) | (u32::from(b[26]) << 16)) + 1;
            let h = (u32::from(b[27]) | (u32::from(b[28]) << 8) | (u32::from(b[29]) << 16)) + 1;
            non_zero(w, h)
        }
        _ => None,
    }
}

fn non_zero(w: u32, h: u32) -> Option<(u32, u32)> {
    if w == 0 || h == 0 {
        None
    } else {
        Some((w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Site;
    use presenter_core::stream::{Frame, ImageFit, SceneKind, StreamElementProps};
    use presenter_kit::Why;
    use std::time::Duration;

    fn minimal_png(w: u32, h: u32) -> Vec<u8> {
        let mut v = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        v.extend_from_slice(&[0, 0, 0, 13]); // IHDR length
        v.extend_from_slice(b"IHDR");
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&[8, 6, 0, 0, 0]); // bit depth, color, etc.
        v
    }

    fn minimal_jpeg(w: u16, h: u16) -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8]; // SOI
        v.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00]); // APP0 (len 4)
        v.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]); // SOF0, len 17, precision 8
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&[0x03, 0x01, 0x22, 0x00]); // components (partial, enough)
        v
    }

    fn minimal_webp_vp8x(w: u32, h: u32) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&[0, 0, 0, 0]); // file size (ignored by parser)
        v.extend_from_slice(b"WEBP");
        v.extend_from_slice(b"VP8X");
        v.extend_from_slice(&[0, 0, 0, 10]); // chunk size
        v.extend_from_slice(&[0, 0, 0, 0]); // flags + reserved
        let wm1 = w - 1;
        let hm1 = h - 1;
        v.extend_from_slice(&[
            (wm1 & 0xFF) as u8,
            ((wm1 >> 8) & 0xFF) as u8,
            ((wm1 >> 16) & 0xFF) as u8,
        ]);
        v.extend_from_slice(&[
            (hm1 & 0xFF) as u8,
            ((hm1 >> 8) & 0xFF) as u8,
            ((hm1 >> 16) & 0xFF) as u8,
        ]);
        v
    }

    #[test]
    fn a_picture_is_known_by_its_first_bytes() {
        for (bytes, kind) in [
            (minimal_png(1920, 1080), Kind::Png),
            (minimal_jpeg(1920, 1080), Kind::Jpeg),
            (minimal_webp_vp8x(1920, 1080), Kind::Webp),
        ] {
            assert_eq!(Kind::of(&bytes), Some(kind));
            assert_eq!(size_of(kind, &bytes), Some((1920, 1080)), "{kind:?}");
            assert_eq!(size_of(kind, &bytes[..12]), None, "{kind:?} cut off");
            assert_eq!(Kind::of_mime(kind.mime()), Some(kind));
        }
        for other in [b"GIF89a...........".as_slice(), b"RIFF....WAVE", b""] {
            assert_eq!(Kind::of(other), None);
        }
    }

    #[tokio::test]
    async fn a_picture_sent_twice_is_one() {
        let site = Site::new().await;
        let assets = &site.graphics.assets;
        let first = assets.add(Some("logo.png".to_string()), minimal_png(4, 3));
        let first = first.await.unwrap();
        assert_eq!((first.width, first.height), (Some(4), Some(3)));
        let again = assets.add(None, minimal_png(4, 3)).await.unwrap();
        assert_eq!(again.id, first.id);
        assert_eq!(again.original_filename, "logo.png");

        let picture = assets.read(first.id).await.unwrap();
        assert_eq!(picture.ending, "png");
        assert_eq!(picture.bytes, minimal_png(4, 3));
    }

    #[tokio::test]
    async fn what_is_no_picture_is_refused() {
        let site = Site::new().await;
        let refused = site.graphics.assets.add(None, b"%PDF-1.7".as_slice()).await;
        let refused = refused.unwrap_err();
        assert_eq!(refused.downcast_ref::<Refusal>().unwrap().why, Why::Unfit);
        assert!(site.graphics.assets.list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_picture_that_is_drawn_stays_with_its_file() {
        let site = Site::new().await;
        let graphics = &site.graphics;
        let picture = graphics.assets.add(None, minimal_png(4, 3)).await.unwrap();
        let scene = site.scene("wide", "Logo", SceneKind::Overlay).await;
        let drawn = StreamElementProps::Image {
            asset_id: picture.id,
            frame: Frame {
                x_pct: 0.0,
                y_pct: 0.0,
                w_pct: 10.0,
                h_pct: 10.0,
            },
            fit: ImageFit::Contain,
            opacity: 1.0,
        };
        let element = graphics.scenes.add_element(scene, drawn).await.unwrap();

        assert!(graphics.assets.delete(picture.id).await.is_err());
        assert!(graphics.assets.read(picture.id).await.is_ok());

        graphics.scenes.delete_element(element.id).await.unwrap();
        graphics.assets.delete(picture.id).await.unwrap();
        assert!(graphics.assets.read(picture.id).await.is_err());
        let left = std::fs::read_dir(graphics.assets.files.folder()).unwrap();
        assert_eq!(left.count(), 0);
    }

    /// The start goes on beside the first requests.
    #[tokio::test]
    async fn the_start_leaves_what_is_just_being_sent() {
        let site = Site::new().await;
        let assets = &site.graphics.assets;
        let half = assets.files.folder().join(".upload-1234.tmp");
        std::fs::create_dir_all(assets.files.folder()).unwrap();
        std::fs::write(&half, b"pict").unwrap();

        let being_sent = assets.turn.lock().await;
        let start = assets.prepare();
        let start = tokio::time::timeout(Duration::from_millis(200), start);
        assert!(start.await.is_err());
        assert!(half.exists());
        drop(being_sent);

        assets.prepare().await;
        assert!(!half.exists());
    }

    /// The row would stay without its file.
    #[tokio::test]
    async fn a_picture_sent_while_it_is_deleted_is_whole_or_gone() {
        let site = Site::new().await;
        let assets = &site.graphics.assets;
        for _ in 0..20 {
            let picture = assets.add(None, minimal_png(4, 3)).await.unwrap();
            let sent = assets.add(None, minimal_png(4, 3));
            let (deleted, sent) = tokio::join!(assets.delete(picture.id), sent);
            deleted.unwrap();
            sent.unwrap();
            for left in assets.list().await.unwrap() {
                assert!(assets.read(left.id).await.is_ok(), "a row without its file");
                assets.delete(left.id).await.unwrap();
            }
        }
    }
}
