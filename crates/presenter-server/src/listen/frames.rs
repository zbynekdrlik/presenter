//! A microphone's sound as its readers take it: 16 kHz mono s16 (what Soniox
//! and Gemini Live take), cut from ONE stream into 20 ms chunks and 100 ms
//! frames. The guests' translation and `pulpit` read the chunks, so an onset
//! never waits for a whole frame (#999 L6e); the transcription and the recorder
//! read the frames.

use std::sync::Arc;

/// One 20 ms chunk, shared by its readers.
pub(crate) type MicChunk = Arc<[i16]>;
/// One 100 ms frame: five chunks in a row.
pub(crate) type MicFrame = Arc<[i16]>;

pub(crate) const CHUNK_SAMPLES: usize = 320;
pub(crate) const FRAME_SAMPLES: usize = 1_600;
/// Full scale is ±32767 on both sides.
const FULL_SCALE: f32 = 32_767.0;

/// What a stretch of sound completed, each kind in order.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Cut {
    pub(crate) chunks: Vec<MicChunk>,
    pub(crate) frames: Vec<MicFrame>,
}

/// Cuts one microphone's stream; what completes neither piece waits here.
#[derive(Debug, Default)]
pub(crate) struct Cutter {
    chunk: Vec<i16>,
    frame: Vec<i16>,
}

impl Cutter {
    pub(crate) fn push(&mut self, samples: &[f32]) -> Cut {
        let mut cut = Cut::default();
        for &sample in samples {
            self.chunk.push(to_i16(sample));
            if self.chunk.len() < CHUNK_SAMPLES {
                continue;
            }
            self.frame.extend_from_slice(&self.chunk);
            cut.chunks.push(std::mem::take(&mut self.chunk).into());
            if self.frame.len() == FRAME_SAMPLES {
                cut.frames.push(std::mem::take(&mut self.frame).into());
            }
        }
        cut
    }
}

/// Past full scale is full scale; a sample that is no number is silence.
pub(super) fn to_i16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * FULL_SCALE).round() as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rising ramp: every sample differs from its neighbours.
    fn ramp(samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|k| k as f32 / samples as f32 - 0.5)
            .collect()
    }

    #[test]
    fn a_chunk_leaves_as_soon_as_it_is_complete_and_five_make_a_frame() {
        let mut cutter = Cutter::default();
        let sound = ramp(2 * FRAME_SAMPLES);
        let (mut chunks, mut frames) = (Vec::new(), Vec::new());
        for (k, piece) in sound.chunks(CHUNK_SAMPLES).enumerate() {
            let cut = cutter.push(piece);
            assert_eq!(cut.chunks.len(), 1, "20 ms in, one chunk out at once");
            assert_eq!(cut.frames.len(), usize::from(k % 5 == 4));
            chunks.extend(cut.chunks);
            frames.extend(cut.frames);
        }
        assert_eq!(frames.len(), 2);
        assert_eq!(frames.concat(), chunks.concat(), "the same stream");
        assert_eq!(
            cutter.push(&[0.5; CHUNK_SAMPLES - 1]),
            Cut::default(),
            "one sample short: nothing yet"
        );
        assert_eq!(cutter.push(&[0.5]).chunks.len(), 1);
    }

    #[test]
    fn pieces_of_any_size_give_the_same_stream() {
        let sound = ramp(FRAME_SAMPLES);
        let whole = Cutter::default().push(&sound);
        for size in [1, 43, 97, 700] {
            let mut cutter = Cutter::default();
            let mut cut = Cut::default();
            for piece in sound.chunks(size) {
                let next = cutter.push(piece);
                cut.chunks.extend(next.chunks);
                cut.frames.extend(next.frames);
            }
            assert_eq!(cut, whole, "pieces of {size}");
        }
    }

    #[test]
    fn a_sample_is_scaled_to_full_scale_and_never_past_it() {
        let samples = [0.0, 0.5, 1.0, -1.0, 7.0, -7.0, f32::NAN];
        assert_eq!(
            samples.map(to_i16),
            [0, 16_384, 32_767, -32_767, 32_767, -32_767, 0]
        );
    }
}
