//! MP3 frames of a TTS answer, joined into one chapter file (#1051).
//!
//! Each verse is synthesised on its own, so each answer may start with an ID3
//! tag and a Xing / Info / VBRI header frame. Both are dropped: a Xing header
//! at the start of the joined file would tell the browser the whole chapter is
//! one verse long. What is left are plain audio frames, so a verse lasts
//! exactly `frames × samples per frame ÷ sample rate` seconds.

use std::time::Duration;

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Mp3Error {
    #[error("no MP3 audio frame in the answer")]
    NoFrames,
    #[error("the verses come at different sample rates ({0} Hz and {1} Hz)")]
    RateMismatch(u32, u32),
}

/// The audio frames of one answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mp3Audio {
    pub bytes: Vec<u8>,
    pub samples: u64,
    pub sample_rate: u32,
}

impl Mp3Audio {
    pub(super) fn seconds(&self) -> f64 {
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
    let at = 4 + if header.crc { 2 } else { 0 } + side_info(header);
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
pub fn audio_frames(answer: &[u8]) -> Result<Mp3Audio, Mp3Error> {
    let mut rest = skip_id3v2(answer);
    if rest.len() >= 128 && &rest[rest.len() - 128..rest.len() - 125] == b"TAG" {
        rest = &rest[..rest.len() - 128];
    }
    let mut bytes = Vec::with_capacity(rest.len());
    let mut samples = 0_u64;
    let mut sample_rate = 0_u32;
    let mut at = 0;
    let mut resyncing = false;
    while at + 4 <= rest.len() {
        let Some(found) = header(&rest[at..]).filter(|h| at + h.length <= rest.len()) else {
            at += 1;
            resyncing = true;
            continue;
        };
        // After skipped bytes a sync may be a chance match in the junk: only
        // a frame followed by another frame (or the end) counts.
        let end = at + found.length;
        if resyncing && end != rest.len() && header(&rest[end..]).is_none() {
            at += 1;
            continue;
        }
        resyncing = false;
        let frame = &rest[at..end];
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
pub(super) fn join(verses: Vec<Mp3Audio>) -> Result<(Vec<f64>, Mp3Audio), Mp3Error> {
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

/// `audio` and at least this long a silence: frames like its first one whose
/// side information is all zero, which every decoder plays as nothing.
pub(super) fn then_silence(mut audio: Mp3Audio, silence: Duration) -> Mp3Audio {
    let Some([b0, b1, b2, b3]) = audio.bytes.first_chunk::<4>().copied() else {
        return audio;
    };
    // The same bitrate, no CRC, no padding.
    let silent = [b0, b1 | 1, b2 & !0b10, b3];
    let Some(frame) = header(&silent) else {
        return audio;
    };
    let mut missing = silence.as_secs_f64() * f64::from(frame.sample_rate);
    while missing > 0.0 {
        audio.bytes.extend_from_slice(&silent);
        audio
            .bytes
            .extend(std::iter::repeat_n(0_u8, frame.length - silent.len()));
        audio.samples += u64::from(frame.samples);
        missing -= f64::from(frame.samples);
    }
    audio
}

/// Side-information bytes of a Layer III frame.
fn side_info(header: FrameHeader) -> usize {
    match (header.mpeg1, header.mono) {
        (true, true) => 17,
        (true, false) => 32,
        (false, true) => 9,
        (false, false) => 17,
    }
}

/// Where each frame of plain joined frames starts.
fn frame_offsets(bytes: &[u8]) -> Vec<usize> {
    let mut offsets = Vec::new();
    let mut at = 0;
    while let Some(found) = bytes.get(at..).and_then(header) {
        offsets.push(at);
        at += found.length;
    }
    offsets
}

/// The joined chapter as a file a browser can seek in: a Xing header frame
/// (frame count, byte count, a 100-entry table of contents) before the audio.
/// Without it a browser seeks by a bitrate guess, which is only right for a
/// constant-bitrate stream; the verse starts stay exact either way (the header
/// carries no audio and every reader skips it).
pub(super) fn seekable(joined: &Mp3Audio) -> Vec<u8> {
    let offsets = frame_offsets(&joined.bytes);
    let Some(first) = joined.bytes.get(..4).and_then(header) else {
        return joined.bytes.clone();
    };
    let side = side_info(first);
    let payload = 4 + side + 4 + 4 + 4 + 4 + 100;
    let (b0, b1, b2, b3) = (
        joined.bytes[0],
        joined.bytes[1] | 1,
        joined.bytes[2],
        joined.bytes[3],
    );
    // The smallest bitrate whose frame holds the payload (no CRC, no padding).
    let Some((frame, length)) = (1_u8..15).find_map(|index| {
        let candidate = [b0, b1, (index << 4) | (b2 & 0x0C), b3];
        header(&candidate)
            .filter(|h| h.length >= payload)
            .map(|h| (candidate, h.length))
    }) else {
        return joined.bytes.clone();
    };
    let total = length + joined.bytes.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&frame);
    out.extend(std::iter::repeat_n(0_u8, side));
    out.extend_from_slice(b"Xing");
    out.extend_from_slice(&7_u32.to_be_bytes());
    out.extend_from_slice(&(offsets.len() as u32).to_be_bytes());
    out.extend_from_slice(&(total as u32).to_be_bytes());
    for percent in 0..100_usize {
        let index = percent * offsets.len() / 100;
        let byte = offsets.get(index).map_or(joined.bytes.len(), |o| *o) + length;
        out.push(((byte * 256) / total).min(255) as u8);
    }
    out.resize(length, 0);
    out.extend_from_slice(&joined.bytes);
    out
}

/// #1067: the frames of a stored chapter file from `start` up to `end`
/// (seconds; `None` = the file's end) as a file of their own, led by its own
/// Xing header (an exact duration). A verse start is a whole number of frames
/// (each verse is its own synthesis, joined frame by frame), so the cut lands
/// exactly on it; a time between two frames goes to the nearer boundary.
/// `None` when the span holds no frame.
pub(super) fn slice(file: &[u8], start: f64, end: Option<f64>) -> Option<Vec<u8>> {
    Some(seekable(&cut(file, start, end)?))
}

/// The same cut with the whole file `before` in front of it (#1171: the place
/// of the verses). `None` also when the two cannot be one file.
pub(super) fn slice_after(
    before: &[u8],
    file: &[u8],
    start: f64,
    end: Option<f64>,
) -> Option<Vec<u8>> {
    let parts = vec![audio_frames(before).ok()?, cut(file, start, end)?];
    let (_, joined) = join(parts).ok()?;
    Some(seekable(&joined))
}

fn cut(file: &[u8], start: f64, end: Option<f64>) -> Option<Mp3Audio> {
    let audio = audio_frames(file).ok()?;
    let rate = f64::from(audio.sample_rate);
    let first = (start.max(0.0) * rate).round() as u64;
    let last = end.map(|end| (end.max(0.0) * rate).round() as u64);
    let mut begin = None;
    let mut finish = audio.bytes.len();
    let mut samples = 0_u64;
    let mut kept = 0_u64;
    for offset in frame_offsets(&audio.bytes) {
        let frame = header(&audio.bytes[offset..])?;
        // The frame's middle: a time before it belongs to this frame's start.
        let middle = samples + u64::from(frame.samples) / 2;
        if last.is_some_and(|last| middle >= last) {
            finish = offset;
            break;
        }
        if begin.is_none() && middle >= first {
            begin = Some(offset);
        }
        if begin.is_some() {
            kept += u64::from(frame.samples);
        }
        samples += u64::from(frame.samples);
    }
    let begin = begin.filter(|begin| *begin < finish)?;
    Some(Mp3Audio {
        bytes: audio.bytes[begin..finish].to_vec(),
        samples: kept,
        sample_rate: audio.sample_rate,
    })
}

/// `count` silent MPEG-2 Layer III frames, 24 kHz mono 32 kbps
/// (Soniox answers 24 kHz mono MP3 too): all-zero side info decodes as silence. For tests and the E2E fake.
#[cfg(any(test, feature = "test-helpers"))]
pub fn silent_frames(count: usize) -> Vec<u8> {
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
    fn a_false_sync_in_junk_does_not_swallow_frames() {
        // A stray sync word whose "frame" would run over the real next frame.
        let mut answer = vec![0x00, 0xFF, 0xF3, 0x44, 0xC0, 0x01];
        answer.extend(silent_frames(3));
        let audio = audio_frames(&answer).unwrap();
        assert_eq!(audio.samples, 3 * 576);
        assert_eq!(audio.bytes, silent_frames(3));
    }

    #[test]
    fn the_seekable_file_leads_with_a_xing_table_and_keeps_its_length() {
        let joined = audio_frames(&silent_frames(250)).unwrap();
        let file = seekable(&joined);
        // MPEG-2 mono: "Xing" after 4 header + 9 side-information bytes.
        assert_eq!(&file[13..17], b"Xing");
        assert_eq!(u32::from_be_bytes(file[17..21].try_into().unwrap()), 7);
        assert_eq!(u32::from_be_bytes(file[21..25].try_into().unwrap()), 250);
        assert_eq!(
            u32::from_be_bytes(file[25..29].try_into().unwrap()) as usize,
            file.len()
        );
        let toc = &file[29..129];
        assert!(toc.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(toc[0] < 20 && toc[99] > 240, "{toc:?}");
        // Every reader drops the header: the audio and its length are unchanged.
        let read = audio_frames(&file).unwrap();
        assert_eq!(read.samples, joined.samples);
        assert_eq!(read.bytes, joined.bytes);
    }

    #[test]
    fn a_silence_is_whole_frames_of_the_same_kind_after_the_audio() {
        let audio = audio_frames(&silent_frames(10)).unwrap();
        let quiet = then_silence(audio.clone(), Duration::from_millis(500));
        // 0.5 s is 20.8 frames of 24 ms: the next whole one.
        assert_eq!(quiet.samples, (10 + 21) * 576);
        assert_eq!(audio_frames(&quiet.bytes).unwrap(), quiet);
        assert_eq!(then_silence(audio.clone(), Duration::ZERO), audio);
        // MPEG-1, 128 kbps, 44.1 kHz, with padding: silent frames carry none.
        let mut padded = vec![0xFF, 0xFB, 0x92, 0x44];
        padded.resize(418, 7);
        let quiet = then_silence(audio_frames(&padded).unwrap(), Duration::from_millis(30));
        assert_eq!(quiet.samples, 3 * 1152);
        assert_eq!(quiet.bytes.len(), 418 + 2 * 417);
        assert_eq!(audio_frames(&quiet.bytes).unwrap(), quiet);
    }

    #[test]
    fn a_slice_after_a_place_starts_with_the_whole_place() {
        let verse = |frames| audio_frames(&silent_frames(frames)).unwrap();
        let (starts, joined) = join(vec![verse(25), verse(50), verse(10)]).unwrap();
        let chapter = seekable(&joined);
        let place = seekable(&verse(7));
        let file = slice_after(&place, &chapter, starts[1], Some(starts[2])).unwrap();
        assert_eq!(audio_frames(&file).unwrap().samples, (7 + 50) * 576);
        assert_eq!(&file[13..17], b"Xing", "one header, of the whole file");
        assert_eq!(slice_after(&place, &chapter, starts[2] + 9.0, None), None);
        assert_eq!(slice_after(b"no audio", &chapter, 0.0, None), None);
        let mut other_rate = vec![0xFF, 0xFB, 0x90, 0x44];
        other_rate.resize(417, 0);
        assert_eq!(slice_after(&other_rate, &chapter, 0.0, None), None);
    }

    #[test]
    fn a_slice_is_exactly_the_frames_between_two_verse_starts() {
        let verse = |frames| audio_frames(&silent_frames(frames)).unwrap();
        let (starts, joined) = join(vec![verse(25), verse(50), verse(10)]).unwrap();
        let file = seekable(&joined);
        // Verse 2 alone: frames 25..75.
        let middle = slice(&file, starts[1], Some(starts[2])).unwrap();
        let read = audio_frames(&middle).unwrap();
        assert_eq!(read.bytes, silent_frames(50));
        assert!((read.seconds() - 1.2).abs() < 1e-9);
        assert_eq!(&middle[13..17], b"Xing", "its own exact-length header");
        // The last verse runs to the file's end; the first starts at 0.
        assert_eq!(
            audio_frames(&slice(&file, starts[2], None).unwrap())
                .unwrap()
                .bytes,
            silent_frames(10)
        );
        assert_eq!(
            audio_frames(&slice(&file, 0.0, Some(starts[1])).unwrap())
                .unwrap()
                .samples,
            25 * 576
        );
        // A time a few ms off a boundary still cuts on it.
        let near = slice(&file, starts[1] + 0.004, Some(starts[2] - 0.004)).unwrap();
        assert_eq!(audio_frames(&near).unwrap().bytes, silent_frames(50));
        // Nothing between the two times, or past the end: no file.
        assert_eq!(slice(&file, starts[2], Some(starts[2])), None);
        assert_eq!(slice(&file, 99.0, None), None);
        assert_eq!(slice(b"not audio", 0.0, None), None);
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
