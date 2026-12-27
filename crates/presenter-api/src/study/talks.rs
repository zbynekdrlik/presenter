//! The summaries of talks from YouTube (#1080).

use presenter_core::talk_summary::{TalkSummary, TalkSummaryList, TalkSummaryRequest};

crate::endpoints! {
    /// Whether this site makes summaries, and the newest 50 without their texts.
    ListTalks = Get "/study/talk-summaries" () => TalkSummaryList;
    /// One with its text.
    ReadTalk = Get "/study/talk-summaries/{id}" (at: i64) => TalkSummary;
    /// Start one, or get the stored one of that video unless `again`.
    StartTalk = Post "/study/talk-summaries" (ask: TalkSummaryRequest) => TalkSummary;
}
