//! The sermon's timer in words and colours, the same for the operator and for the
//! preacher's tablet.

use presenter_core::{PreachTimerSnapshot, TimerState};

/// "3:07", and from an hour up "1:03:07".
pub fn length(seconds: i64) -> String {
    let seconds = seconds.unsigned_abs();
    let (h, m, s) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// How the running sermon stands against its limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitZone {
    /// It does not run, or has no limit.
    None,
    Within,
    /// The last tenth.
    Ending,
    Over,
}

impl LimitZone {
    pub fn of(sermon: &PreachTimerSnapshot) -> Self {
        let (TimerState::Running, Some(limit)) = (sermon.state, sermon.limit_seconds) else {
            return Self::None;
        };
        let elapsed = sermon.seconds_elapsed.max(0) as f64;
        match limit as f64 {
            limit if elapsed >= limit => Self::Over,
            limit if elapsed >= limit * 0.9 => Self::Ending,
            _ => Self::Within,
        }
    }

    /// For the style sheets (`data-zone`).
    pub fn word(self) -> &'static str {
        match self {
            Self::None => "neutral",
            Self::Within => "green",
            Self::Ending => "orange",
            Self::Over => "red",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_has_hours_only_when_it_needs_them() {
        assert_eq!(length(0), "0:00");
        assert_eq!(length(187), "3:07");
        assert_eq!(length(3599), "59:59");
        assert_eq!(length(3787), "1:03:07");
        assert_eq!(length(-61), "1:01");
    }

    #[test]
    fn a_sermon_nears_its_limit_in_the_last_tenth() {
        let zone = |state, seconds_elapsed, limit_seconds| {
            LimitZone::of(&PreachTimerSnapshot {
                state,
                seconds_elapsed,
                limit_seconds,
            })
        };
        let runs = TimerState::Running;
        assert_eq!(zone(runs, 0, Some(600)), LimitZone::Within);
        assert_eq!(zone(runs, 539, Some(600)), LimitZone::Within);
        assert_eq!(zone(runs, 540, Some(600)), LimitZone::Ending);
        assert_eq!(zone(runs, 599, Some(600)), LimitZone::Ending);
        assert_eq!(zone(runs, 600, Some(600)), LimitZone::Over);
        assert_eq!(zone(runs, 0, Some(0)), LimitZone::Over);
        assert_eq!(zone(runs, 9_999, None), LimitZone::None);
        assert_eq!(zone(TimerState::Paused, 700, Some(600)), LimitZone::None);
        assert_eq!(zone(TimerState::Idle, 0, Some(600)), LimitZone::None);
    }
}
