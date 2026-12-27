//! The countdown to the start and the preacher's time.

use presenter_core::{TimerCommand, TimersOverview};

crate::endpoints! {
    ReadTimers = Get "/timers/overview" () => TimersOverview;
    /// Answers with the timers after it.
    CommandTimers = Post "/timers/command" (ask: TimerCommand) => TimersOverview;
}
