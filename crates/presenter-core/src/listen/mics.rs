//! The microphones (#933, #852 28.11). Presenter's own Dante device has four
//! fixed mono RX channels, one per handheld (post-fader, so a muted one is
//! digital silence; SNV patches two, PP three, an unpatched one is silence), on
//! every box that names a Dante interface. Which source feeds a channel is Dante
//! patching, never a choice made in Presenter: there is nothing to set up here.

use serde::{Deserialize, Serialize};

/// The RX channels of Presenter's Dante device, in order.
pub const MIC_CHANNELS: [&str; 4] = ["mic 1", "mic 2", "mic 3", "mic 4"];
/// The virtual microphone that forwards ONE voiced microphone at a time (#852
/// 28.11: a selector, never a sum). The guests' translation reads it; it is not
/// in [`fixed_mics`].
pub const PULPIT_MIC_ID: &str = "pulpit";

const MIC_ID_MAX_CHARS: usize = 20;

/// One microphone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mic {
    /// Names its recordings, its transcript and its day's usage.
    pub id: String,
    pub name: String,
    /// Our RX channel, as Dante Controller lists it.
    pub channel: String,
}

/// The four microphones, in channel order.
pub fn fixed_mics() -> Vec<Mic> {
    (1..)
        .zip(MIC_CHANNELS)
        .map(|(number, channel)| Mic {
            id: format!("dante-mic-{number}"),
            name: format!("Dante mic {number}"),
            channel: channel.to_string(),
        })
        .collect()
}

/// Whether `id` may name a file: a recording starts with it.
pub(crate) fn is_valid_mic_id(id: &str) -> bool {
    (1..=MIC_ID_MAX_CHARS).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_four_microphones_and_their_ids_can_name_a_file() {
        let mics = fixed_mics();
        let ids: Vec<&str> = mics.iter().map(|mic| mic.id.as_str()).collect();
        assert_eq!(
            ids,
            ["dante-mic-1", "dante-mic-2", "dante-mic-3", "dante-mic-4"],
            "the recordings and the day's usage are stored under these"
        );
        assert_eq!(mics[2].name, "Dante mic 3");
        assert_eq!(mics[2].channel, "mic 3");
        assert!(ids.iter().all(|id| is_valid_mic_id(id)));
        assert!(!ids.contains(&PULPIT_MIC_ID));
    }

    #[test]
    fn an_id_that_cannot_name_a_file_is_not_one() {
        for bad in ["", "Guest", "mic 1", "../x", "a_b", "abcdefghijklmnopqrstu"] {
            assert!(!is_valid_mic_id(bad), "{bad:?}");
        }
        assert!(is_valid_mic_id("abcdefghijklmnopqrst"));
    }
}
