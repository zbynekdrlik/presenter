//! MP3 frames of a TTS answer, joined into one chapter file (#1051).
//!
//! Each verse is synthesised on its own, so each answer may start with an ID3
//! tag and a Xing / Info / VBRI header frame. Both are dropped: a Xing header
//! at the start of the joined file would tell the browser the whole chapter is
//! one verse long. What is left are plain audio frames, so a verse lasts
//! exactly `frames × samples per frame ÷ sample rate` seconds.

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum Mp3Error {
    #[error("no MP3 audio frame in the answer")]
    NoFrames,
    #[error("the verses come at different sample rates ({0} Hz and {1} Hz)")]
    RateMismatch(u32, u32),
}

/// The audio frames of one answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mp3Audio {
    pub(crate) bytes: Vec<u8>,
    pub(crate) samples: u64,
    pub(crate) sample_rate: u32,
}

impl Mp3Audio {
    pub(crate) fn seconds(&self) -> f64 {
        if self.sample_rate == 0 {
            return 0.0;
        }
        self.samples as f64 / f64::from(self.sample_rate)
    }
}

/// One frame header, read from four bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FrameHeader {
    mpeg1: bool,
    mono: bool,
    crc: bool,
    sample_rate: u32,
    length: usize,
    samples: u32,
}

const BITRATES_V1: [u32; 15] = [
    0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
];
const BITRATES_V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

/// A Layer III frame header at the start of `bytes`, `None` for anything else
/// (free bitrate, a reserved field, another layer).
fn header(bytes: &[u8]) -> Option<FrameHeader> {
    let [b0, b1, b2, b3] = *bytes.get(..4)? else {
        return None;
    };
    if b0 != 0xFF || b1 & 0xE0 != 0xE0 {
        return None;
    }
    let version = (b1 >> 3) & 0b11;
    let layer = (b1 >> 1) & 0b11;
    if version == 0b01 || layer != 0b01 {
        return None;
    }
    let mpeg1 = version == 0b11;
    let bitrate_index = usize::from(b2 >> 4);
    let rate_index = usize::from((b2 >> 2) & 0b11);
    if bitrate_index == 0 || bitrate_index == 15 || rate_index == 3 {
        return None;
    }
    let rates: [u32; 3] = match version {
        0b11 => [44_100, 48_000, 32_000],
        0b10 => [22_050, 24_000, 16_000],
        _ => [11_025, 12_000, 8_000],
    };
    let sample_rate = rates[rate_index];
    let bitrate = if mpeg1 {
        BITRATES_V1[bitrate_index]
    } else {
        BITRATES_V2[bitrate_index]
    } * 1000;
    let padding = usize::from((b2 >> 1) & 1);
    let factor = if mpeg1 { 144 } else { 72 };
    let length = (factor * bitrate / sample_rate) as usize + padding;
    Some(FrameHeader {
        mpeg1,
        mono: b3 >> 6 == 0b11,
        crc: b1 & 1 == 0,
        sample_rate,
        length,
        samples: if mpeg1 { 1152 } else { 576 },
    })
}

/// Is this frame the encoder's Xing / Info / VBRI header (no audio)?
fn is_info_frame(frame: &[u8], header: FrameHeader) -> bool {
    let side_info = match (header.mpeg1, header.mono) {
        (true, true) => 17,
        (true, false) => 32,
        (false, true) => 9,
        (false, false) => 17,
    };
    let at = 4 + if header.crc { 2 } else { 0 } + side_info;
    let tag = |offset: usize| frame.get(offset..offset + 4);
    matches!(tag(at), Some(b"Xing" | b"Info")) || tag(36) == Some(b"VBRI")
}

/// The bytes after a leading ID3v2 tag.
fn skip_id3v2(bytes: &[u8]) -> &[u8] {
    if bytes.len() < 10 || &bytes[..3] != b"ID3" {
        return bytes;
    }
    let size = bytes[6..10]
        .iter()
        .fold(0usize, |acc, byte| (acc << 7) | usize::from(byte & 0x7F));
    let footer = if bytes[5] & 0x10 != 0 { 10 } else { 0 };
    bytes.get(10 + size + footer..).unwrap_or(&[])
}

/// The audio frames of one TTS answer: tags and info frames dropped, anything
/// between frames skipped.
pub(crate) fn audio_frames(answer: &[u8]) -> Result<Mp3Audio, Mp3Error> {
    let mut rest = skip_id3v2(answer);
    if rest.len() >= 128 && &rest[rest.len() - 128..rest.len() - 125] == b"TAG" {
        rest = &rest[..rest.len() - 128];
    }
    let mut bytes = Vec::with_capacity(rest.len());
    let mut samples = 0_u64;
    let mut sample_rate = 0_u32;
    let mut at = 0;
    while at + 4 <= rest.len() {
        let Some(found) = header(&rest[at..]).filter(|h| at + h.length <= rest.len()) else {
            at += 1;
            continue;
        };
        let frame = &rest[at..at + found.length];
        if !is_info_frame(frame, found) {
            if sample_rate != 0 && sample_rate != found.sample_rate {
                return Err(Mp3Error::RateMismatch(sample_rate, found.sample_rate));
            }
            sample_rate = found.sample_rate;
            samples += u64::from(found.samples);
            bytes.extend_from_slice(frame);
        }
        at += found.length;
    }
    if samples == 0 {
        return Err(Mp3Error::NoFrames);
    }
    Ok(Mp3Audio {
        bytes,
        samples,
        sample_rate,
    })
}

/// Joins the verses into one file: each verse's start in seconds, and the
/// whole file.
pub(crate) fn join(verses: Vec<Mp3Audio>) -> Result<(Vec<f64>, Mp3Audio), Mp3Error> {
    let mut starts = Vec::with_capacity(verses.len());
    let mut joined = Mp3Audio {
        bytes: Vec::new(),
        samples: 0,
        sample_rate: 0,
    };
    for verse in verses {
        if joined.sample_rate != 0 && joined.sample_rate != verse.sample_rate {
            return Err(Mp3Error::RateMismatch(
                joined.sample_rate,
                verse.sample_rate,
            ));
        }
        joined.sample_rate = verse.sample_rate;
        starts.push(joined.seconds());
        joined.samples += verse.samples;
        joined.bytes.extend_from_slice(&verse.bytes);
    }
    if joined.samples == 0 {
        return Err(Mp3Error::NoFrames);
    }
    Ok((starts, joined))
}

/// `count` silent MPEG-2 Layer III frames, 24 kHz mono 32 kbps
/// (Soniox answers 24 kHz mono MP3 too): all-zero side info decodes as silence. For tests and the E2E fake.
#[cfg(test)]
pub(crate) fn silent_frames(count: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(count * 96);
    for _ in 0..count {
        out.extend_from_slice(&[0xFF, 0xF3, 0x44, 0xC0]);
        out.extend(std::iter::repeat_n(0_u8, 92));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xing_frame() -> Vec<u8> {
        let mut frame = vec![0xFF, 0xF3, 0x44, 0xC0];
        frame.extend(std::iter::repeat_n(0_u8, 92));
        // MPEG-2 mono: 4 header bytes + 9 side-info bytes.
        frame[13..17].copy_from_slice(b"Xing");
        frame
    }

    #[test]
    fn silent_frames_count_their_samples() {
        let audio = audio_frames(&silent_frames(50)).unwrap();
        assert_eq!(audio.sample_rate, 24_000);
        assert_eq!(audio.samples, 50 * 576);
        assert_eq!(audio.bytes.len(), 50 * 96);
        assert!((audio.seconds() - 1.2).abs() < 1e-9);
    }

    #[test]
    fn id3_tags_and_the_xing_frame_are_dropped() {
        let mut answer = b"ID3\x04\x00\x00\x00\x00\x00\x05abcde".to_vec();
        answer.extend(xing_frame());
        answer.extend(silent_frames(3));
        let mut tag = b"TAG".to_vec();
        tag.resize(128, b' ');
        answer.extend(tag);
        let audio = audio_frames(&answer).unwrap();
        assert_eq!(audio.samples, 3 * 576);
        assert_eq!(audio.bytes, silent_frames(3));
    }

    #[test]
    fn junk_between_frames_is_skipped() {
        let mut answer = silent_frames(1);
        answer.extend(b"\x00\x01junk");
        answer.extend(silent_frames(2));
        let audio = audio_frames(&answer).unwrap();
        assert_eq!(audio.samples, 3 * 576);
    }

    #[test]
    fn an_answer_without_audio_is_refused() {
        assert_eq!(audio_frames(b"not audio"), Err(Mp3Error::NoFrames));
        assert_eq!(audio_frames(&xing_frame()), Err(Mp3Error::NoFrames));
    }

    #[test]
    fn a_frame_running_past_the_end_is_not_counted() {
        let mut answer = silent_frames(2);
        answer.truncate(96 + 50);
        assert_eq!(audio_frames(&answer).unwrap().samples, 576);
    }

    #[test]
    fn mpeg1_frames_are_read_too() {
        // MPEG-1 Layer III, 128 kbps, 44.1 kHz, no padding: 417 bytes.
        let mut frame = vec![0xFF, 0xFB, 0x90, 0x44];
        frame.resize(417, 0);
        let mut answer = frame.clone();
        answer.extend(&frame);
        let audio = audio_frames(&answer).unwrap();
        assert_eq!(audio.sample_rate, 44_100);
        assert_eq!(audio.samples, 2 * 1152);
    }

    #[test]
    fn join_gives_each_verse_its_exact_start() {
        let verse = |frames| audio_frames(&silent_frames(frames)).unwrap();
        let (starts, joined) = join(vec![verse(25), verse(50), verse(10)]).unwrap();
        assert_eq!(starts.len(), 3);
        assert!((starts[0] - 0.0).abs() < 1e-9);
        assert!((starts[1] - 0.6).abs() < 1e-9);
        assert!((starts[2] - 1.8).abs() < 1e-9);
        assert!((joined.seconds() - 2.04).abs() < 1e-9);
        assert_eq!(joined.bytes.len(), 85 * 96);
    }

    #[test]
    fn join_refuses_mixed_rates_and_nothing() {
        let mut other = vec![0xFF, 0xFB, 0x90, 0x44];
        other.resize(417, 0);
        let a = audio_frames(&silent_frames(1)).unwrap();
        let b = audio_frames(&other).unwrap();
        assert_eq!(
            join(vec![a, b]),
            Err(Mp3Error::RateMismatch(24_000, 44_100))
        );
        assert_eq!(join(Vec::new()), Err(Mp3Error::NoFrames));
    }
}
