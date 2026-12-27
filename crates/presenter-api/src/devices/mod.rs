//! The devices of a site: the walls, the televisions, the cameras, Ableton and
//! the buttons, as Settings and the header show them.

pub mod ableton;
pub mod buttons;
pub mod cameras;
pub mod displays;
pub mod walls;

#[cfg(test)]
mod tests {
    use serde_json::to_value;

    use super::cameras::VideoSourceState;
    use super::displays::AndroidStageDisplayState;
    use super::walls::ResolumeConnectionState;
    use crate::pages::{Shell, Use};

    /// A page writes the word into its element, where the styles and the tests
    /// look for the word of the wire.
    #[test]
    fn a_state_is_the_same_word_everywhere() {
        use VideoSourceState as Camera;
        for state in [
            Camera::Unknown,
            Camera::NotFound,
            Camera::Ready,
            Camera::Connecting,
            Camera::NotBroadcasting,
            Camera::Unreachable,
            Camera::Parked,
            Camera::Live,
        ] {
            assert_eq!(to_value(state).unwrap(), state.as_str());
        }
        use AndroidStageDisplayState as Display;
        for state in [
            Display::Disabled,
            Display::Connecting,
            Display::Launching,
            Display::Running,
            Display::Error,
        ] {
            assert_eq!(to_value(state).unwrap(), state.as_str());
        }
        use ResolumeConnectionState as Wall;
        for state in [
            Wall::Disabled,
            Wall::Connecting,
            Wall::Connected,
            Wall::Error,
        ] {
            assert_eq!(to_value(state).unwrap(), state.as_str());
        }
        for shell in [Shell::Phone, Shell::Desktop] {
            assert_eq!(to_value(shell).unwrap(), shell.as_str());
        }
        for kind in Use::ALL {
            assert_eq!(to_value(kind).unwrap(), kind.as_str());
        }
    }
}
