//! What a file is, by its first bytes: its name, and what a browser says of it,
//! may be wrong. And whether a film is one that Chromium plays.

use std::io::{self, SeekFrom};
use std::path::Path;

use tokio::io::{AsyncReadExt, AsyncSeekExt};

/// `None` for what nothing here knows. A type that is known is not yet one that
/// can be used: each place says which it takes.
pub(crate) fn mime_of(bytes: &[u8]) -> Option<&'static str> {
    const BEGINNINGS: [(&[u8], &str); 9] = [
        (b"\x89PNG\r\n\x1a\n", "image/png"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"GIF87a", "image/gif"),
        (b"GIF89a", "image/gif"),
        (b"BM", "image/bmp"),
        (b"ID3", "audio/mpeg"),
        (b"OggS", "audio/ogg"),
        (b"fLaC", "audio/flac"),
        (b"\x1a\x45\xdf\xa3", "video/webm"),
    ];
    let known = BEGINNINGS
        .iter()
        .find(|(beginning, _)| bytes.starts_with(beginning));
    match known {
        // Webm is one kind of Matroska; it says so near its beginning.
        Some((_, "video/webm")) if !has_near_the_beginning(bytes, b"webm") => {
            Some("video/x-matroska")
        }
        Some((_, mime)) => Some(mime),
        None if bytes.starts_with(b"RIFF") => match bytes.get(8..12)? {
            b"WEBP" => Some("image/webp"),
            b"WAVE" => Some("audio/wav"),
            _ => None,
        },
        None if is_mp3_frame(bytes) => Some("audio/mpeg"),
        None => of_boxes(bytes),
    }
}

fn has_near_the_beginning(bytes: &[u8], word: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(64)];
    head.windows(word.len()).any(|here| here == word)
}

/// A song without a tag begins with its first frame: eleven bits set, layer III.
fn is_mp3_frame(bytes: &[u8]) -> bool {
    matches!(bytes, [0xff, second, ..] if second & 0xe0 == 0xe0 && second & 0x06 == 0x02)
}

/// The kinds of picture that a Chromium with the licensed codecs plays.
const PICTURES_IT_PLAYS: [&[u8]; 5] = [b"avc1", b"avc3", b"vp08", b"vp09", b"av01"];
/// More than the index of a film of hours has.
const LARGEST_INDEX: u64 = 64 * 1024 * 1024;

/// Whether an MP4 or MOV has a picture that Chromium plays: an iPhone films in
/// HEVC, of which it plays only the sound. True also when the film does not say.
pub(crate) async fn is_film_for_chromium(film: &Path) -> io::Result<bool> {
    let mut film = tokio::fs::File::open(film).await?;
    let end = film.metadata().await?.len();
    let mut at = 0_u64;
    while end.saturating_sub(at) >= 16 {
        film.seek(SeekFrom::Start(at)).await?;
        let mut head = [0_u8; 16];
        film.read_exact(&mut head).await?;
        let [a, b, c, d, kind @ .., _, _, _, _, _, _, _, _] = head;
        let size = match u32::from_be_bytes([a, b, c, d]) {
            // To the end of the file.
            0 => end - at,
            // Too large for its place: it stands after the kind.
            1 => u64::from_be_bytes(head[8..].try_into().unwrap_or_default()),
            size => u64::from(size),
        };
        if &kind == b"moov" {
            let mut index = Vec::new();
            film.seek(SeekFrom::Start(at)).await?;
            let mut rest = film.take(size.min(LARGEST_INDEX));
            rest.read_to_end(&mut index).await?;
            return Ok(says_what_it_plays(&index));
        }
        match at.checked_add(size) {
            Some(next) if size >= 8 => at = next,
            _ => break,
        }
    }
    Ok(true)
}

/// Each track has a table `stsd` with the kind of its content: after its name come
/// its version, a count and the size of the first entry, four bytes each.
fn says_what_it_plays(index: &[u8]) -> bool {
    let tables = index.windows(20).filter(|here| here.starts_with(b"stsd"));
    let mut kinds = tables.map(|table| &table[16..]).peekable();
    kinds.peek().is_none() || kinds.any(|kind| PICTURES_IT_PLAYS.contains(&kind))
}

/// Files made of boxes: MP4 and its relatives. The first box names the brands.
fn of_boxes(bytes: &[u8]) -> Option<&'static str> {
    match bytes.get(4..8)? {
        b"ftyp" => {}
        // QuickTime from before the brands.
        b"moov" | b"mdat" | b"wide" => return Some("video/quicktime"),
        _ => return None,
    }
    let size = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let first = bytes.get(8..12)?;
    // After the first brand stands its version, then the others.
    let others = bytes.get(16..size.min(bytes.len())).unwrap_or_default();
    if first == b"avif" || others.chunks(4).any(|brand| brand == b"avif") {
        return Some("image/avif");
    }
    Some(match first {
        b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" | b"mif1" | b"msf1" => {
            "image/heic"
        }
        b"qt  " => "video/quicktime",
        b"M4A " | b"M4B " => "audio/mp4",
        _ => "video/mp4",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(brands: &str) -> Vec<u8> {
        let mut bytes = (16 + brands.len() as u32 - 4).to_be_bytes().to_vec();
        bytes.extend(b"ftyp");
        let (first, others) = brands.split_at(4);
        bytes.extend(first.bytes());
        bytes.extend([0; 4]);
        bytes.extend(others.bytes());
        // The box after it is no brand.
        bytes.extend(b"\0\0\0\x08avif");
        bytes
    }

    #[test]
    fn a_file_is_what_its_first_bytes_say() {
        for (bytes, mime) in [
            (b"\x89PNG\r\n\x1a\n....".to_vec(), "image/png"),
            (b"\xff\xd8\xff\xe0..JFIF".to_vec(), "image/jpeg"),
            (b"RIFF....WEBPVP8 ".to_vec(), "image/webp"),
            (b"GIF89a..".to_vec(), "image/gif"),
            (b"BM......".to_vec(), "image/bmp"),
            (b"RIFF....WAVEfmt ".to_vec(), "audio/wav"),
            (b"ID3\x04........".to_vec(), "audio/mpeg"),
            (b"\xff\xfb\x90\x64....".to_vec(), "audio/mpeg"),
            (b"OggS\0\x02......".to_vec(), "audio/ogg"),
            (b"fLaC\0\0\0\x22..".to_vec(), "audio/flac"),
            (b"\x1a\x45\xdf\xa3..\x42\x82\x84webm".to_vec(), "video/webm"),
            (b"\x1a\x45\xdf\xa3..matroska".to_vec(), "video/x-matroska"),
            (boxed("isomiso2avc1mp41"), "video/mp4"),
            (boxed("mp42"), "video/mp4"),
            (boxed("M4A isom"), "audio/mp4"),
            (boxed("qt  "), "video/quicktime"),
            (b"\0\0\0\x08wide\0\0..mdat".to_vec(), "video/quicktime"),
            (boxed("heicmif1"), "image/heic"),
            (boxed("mif1heic"), "image/heic"),
            (boxed("mif1avif"), "image/avif"),
            (boxed("avifmif1"), "image/avif"),
        ] {
            let shown = String::from_utf8_lossy(&bytes).into_owned();
            assert_eq!(mime_of(&bytes), Some(mime), "{shown:?}");
        }
    }

    /// The films of the browser tests, one of them as an iPhone films.
    #[tokio::test]
    async fn a_film_says_whether_chromium_plays_its_picture() {
        let folder = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/e2e/fixtures/playback"
        );
        for (name, plays) in [("film.mp4", true), ("iphone.mov", false)] {
            let film = Path::new(folder).join(name);
            assert_eq!(is_film_for_chromium(&film).await.unwrap(), plays, "{name}");
            let bytes = std::fs::read(&film).unwrap();
            assert!(mime_of(&bytes).is_some_and(|mime| mime.starts_with("video/")));
        }
    }

    #[tokio::test]
    async fn a_film_that_does_not_say_is_left_to_chromium() {
        let tmp = tempfile::tempdir().unwrap();
        let film = tmp.path().join("film");
        let huge = [&1_u32.to_be_bytes()[..], b"mdat", &u64::MAX.to_be_bytes()].concat();
        let nothing = [&0_u32.to_be_bytes()[..], b"mdat", &[0; 40]].concat();
        let too_small = [&3_u32.to_be_bytes()[..], b"free", &[0; 40]].concat();
        let short = [&40_u32.to_be_bytes()[..], b"moov", b"..stsd...."].concat();
        for bytes in [Vec::new(), huge, nothing, too_small, short] {
            std::fs::write(&film, &bytes).unwrap();
            assert!(is_film_for_chromium(&film).await.unwrap(), "{bytes:?}");
        }
    }

    #[test]
    fn what_nobody_knows_is_nothing() {
        for bytes in [
            b"".as_slice(),
            b"B",
            b"RIFF",
            b"RIFF....AVI ",
            b"\xff\xf1\x50\x80 aac",
            b"<svg xmlns=",
            b"%PDF-1.7",
            b"\0\0\0\x18ftyp",
            b"these letters are no film",
        ] {
            assert_eq!(mime_of(bytes), None, "{bytes:?}");
        }
    }
}
