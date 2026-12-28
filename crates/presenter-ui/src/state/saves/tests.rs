use super::*;

type Texts = Saves<u8, &'static str>;
const SLIDE: u8 = 1;
const PAUSE: u32 = 800;

/// A text that is on its way, and the number of its save.
fn sent(saves: &mut Texts, text: &'static str) -> u64 {
    let (commit, step) = saves.commit(SLIDE, text, "stored", false);
    assert_eq!(commit, Commit::Sent, "{text}");
    token(&step, text)
}

fn token(step: &Step<&'static str>, text: &'static str) -> u64 {
    let sending = step.send.as_ref().expect("a save starts");
    assert_eq!(sending.text, text);
    sending.token
}

fn answer(saves: &mut Texts, token: u64, outcome: SaveOutcome) -> Step<&'static str> {
    let step = saves.finish(SLIDE, token, outcome, true);
    step.expect("the save is known")
}

#[test]
fn a_finished_text_goes_out_and_nothing_is_left_of_it() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "new");
    assert!(saves.is_busy(SLIDE) && saves.is_any_in_flight());
    let step = answer(&mut saves, save, SaveOutcome::Saved);
    assert_eq!(step, Step::ended(End::Stored("new")));
    assert!(saves.is_empty() && !saves.is_any_in_flight());
}

#[test]
fn a_text_the_server_has_is_not_sent() {
    let mut saves = Texts::default();
    let (commit, step) = saves.commit(SLIDE, "stored", "stored", false);
    assert_eq!(commit, Commit::Unchanged);
    assert_eq!(step.send, None);
    assert!(saves.is_empty());
}

#[test]
fn a_text_being_typed_goes_out_in_the_pause() {
    let mut saves = Texts::default();
    let first = saves.typed(SLIDE, "n", "stored", PAUSE).wake_in.unwrap();
    let second = saves.typed(SLIDE, "new", "stored", PAUSE).wake_in.unwrap();
    assert_eq!(second.1, PAUSE);
    assert_eq!(saves.woken(SLIDE, first.0), Step::default(), "typed on");
    let step = saves.woken(SLIDE, second.0);
    token(&step, "new");
}

#[test]
fn a_finished_text_does_not_wait_for_the_pause() {
    let mut saves = Texts::default();
    let pause = saves.typed(SLIDE, "new", "stored", PAUSE).wake_in.unwrap();
    sent(&mut saves, "new");
    assert_eq!(saves.woken(SLIDE, pause.0), Step::default());
}

#[test]
fn what_is_typed_during_a_save_waits_for_its_own_pause() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "new");
    let pause = saves.typed(SLIDE, "newer", "stored", PAUSE).wake_in;
    let step = answer(&mut saves, save, SaveOutcome::Saved);
    assert_eq!(step, Step::default(), "still being typed");
    let step = saves.woken(SLIDE, pause.unwrap().0);
    token(&step, "newer");
}

#[test]
fn a_pause_that_ends_during_a_save_sends_after_it() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "new");
    let pause = saves.typed(SLIDE, "newer", "stored", PAUSE).wake_in;
    assert_eq!(saves.woken(SLIDE, pause.unwrap().0), Step::default());
    let step = answer(&mut saves, save, SaveOutcome::Saved);
    token(&step, "newer");
    assert!(step.on_its_way);
}

#[test]
fn of_what_waits_behind_a_save_only_the_newest_goes() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "one");
    for text in ["two", "three"] {
        let (commit, step) = saves.commit(SLIDE, text, "stored", false);
        assert_eq!((commit, step.send), (Commit::Waits, None));
    }
    let step = answer(&mut saves, save, SaveOutcome::Saved);
    token(&step, "three");
}

#[test]
fn the_text_on_its_way_is_not_sent_twice() {
    let mut saves = Texts::default();
    sent(&mut saves, "new");
    let (commit, step) = saves.commit(SLIDE, "new", "stored", true);
    assert_eq!((commit, step), (Commit::OnItsWay, Step::default()));
}

#[test]
fn a_page_being_closed_sends_beside_the_save_on_its_way() {
    let mut saves = Texts::default();
    let older = sent(&mut saves, "one");
    let (commit, step) = saves.commit(SLIDE, "two", "stored", true);
    assert_eq!(commit, Commit::SentBeside);
    let newer = token(&step, "two");
    answer(&mut saves, newer, SaveOutcome::Saved);
    // The older one was taken last: the server has it.
    let step = answer(&mut saves, older, SaveOutcome::Saved);
    token(&step, "two");
}

#[test]
fn what_waits_behind_a_save_goes_beside_it_when_the_page_is_closed() {
    let mut saves = Texts::default();
    sent(&mut saves, "one");
    saves.commit(SLIDE, "two", "stored", false);
    assert!(saves.send_beside(|_| false).is_empty());
    let steps = saves.send_beside(|_| true);
    assert_eq!(steps.len(), 1);
    token(&steps[0].1, "two");
    assert!(saves.send_beside(|_| true).is_empty(), "it is on its way");
}

#[test]
fn a_failed_save_is_tried_again_three_times_by_itself() {
    let mut saves = Texts::default();
    let mut save = sent(&mut saves, "new");
    for (number, wait) in [(1, 2_000), (2, 5_000), (3, 15_000)] {
        let step = answer(&mut saves, save, SaveOutcome::Failed);
        assert!(step.waits_after_failure);
        assert_eq!(saves.failures(SLIDE), number);
        let (pause, wait_ms) = step.wake_in.expect("it is tried again");
        assert_eq!(wait_ms, wait);
        save = token(&saves.woken(SLIDE, pause), "new");
    }
    let step = answer(&mut saves, save, SaveOutcome::Failed);
    assert!(step.waits_after_failure && step.wake_in.is_none());
    assert_eq!(saves.waiting(), [SLIDE]);
    save = token(&saves.go(SLIDE), "new");
    let step = answer(&mut saves, save, SaveOutcome::Saved);
    assert_eq!(step.end, Some(End::Stored("new")));
}

#[test]
fn a_page_with_no_line_to_the_server_keeps_trying() {
    let mut saves = Texts::trying_every(30_000);
    let mut save = sent(&mut saves, "new");
    let mut pauses = Vec::new();
    for _ in 0..5 {
        let step = answer(&mut saves, save, SaveOutcome::Failed);
        let (pause, wait_ms) = step.wake_in.unwrap();
        pauses.push(wait_ms);
        save = token(&saves.woken(SLIDE, pause), "new");
    }
    assert_eq!(pauses, [2_000, 5_000, 15_000, 30_000, 30_000]);
}

#[test]
fn a_timer_of_an_older_failure_does_nothing() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "new");
    let pause = answer(&mut saves, save, SaveOutcome::Failed)
        .wake_in
        .unwrap();
    token(&saves.go(SLIDE), "new");
    assert_eq!(saves.woken(SLIDE, pause.0), Step::default());
}

#[test]
fn a_text_typed_back_goes_again_after_a_lost_answer() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "new");
    answer(&mut saves, save, SaveOutcome::Failed);
    sent(&mut saves, "stored");
    assert_eq!(
        saves.on_server(SLIDE),
        None,
        "it may have taken the new one"
    );
}

#[test]
fn a_failure_of_an_older_text_does_not_hold_up_the_newest() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "one");
    saves.commit(SLIDE, "two", "stored", false);
    let step = answer(&mut saves, save, SaveOutcome::Failed);
    token(&step, "two");
    assert!(!step.waits_after_failure && step.on_its_way);
}

#[test]
fn a_refused_text_is_given_up_and_a_newer_one_goes() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "too long");
    let step = answer(&mut saves, save, SaveOutcome::Refused);
    assert_eq!(step.end, Some(End::Refused("too long")));
    assert!(saves.is_empty());

    let save = sent(&mut saves, "too long");
    saves.commit(SLIDE, "short", "stored", false);
    let step = answer(&mut saves, save, SaveOutcome::Refused);
    token(&step, "short");
}

#[test]
fn a_thing_that_is_gone_leaves_nothing_behind() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "one");
    saves.commit(SLIDE, "two", "stored", false);
    let step = answer(&mut saves, save, SaveOutcome::Gone);
    assert_eq!(step.end, Some(End::Gone));
    assert!(saves.is_empty());
}

#[test]
fn a_failure_gives_up_when_no_field_has_the_text() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "new");
    let step = saves.finish(SLIDE, save, SaveOutcome::Failed, false);
    assert_eq!(step.unwrap().end, Some(End::Lost));
    assert!(saves.is_empty());
}

#[test]
fn an_answer_of_a_forgotten_save_is_nobodys() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "new");
    saves.forget(SLIDE);
    assert_eq!(saves.finish(SLIDE, save, SaveOutcome::Saved, true), None);
    sent(&mut saves, "newer");
    assert_eq!(saves.finish(SLIDE, save, SaveOutcome::Saved, true), None);
}

#[test]
fn a_text_waits_for_another_write_of_the_same_thing() {
    let mut saves = Texts::default();
    saves.hold(SLIDE);
    let (commit, step) = saves.commit(SLIDE, "new", "stored", false);
    assert_eq!((commit, step.send), (Commit::Waits, None));
    assert_eq!(saves.go(SLIDE).send, None);
    let step = saves.free(SLIDE);
    token(&step, "new");
}

#[test]
fn a_text_still_being_typed_does_not_go_when_the_other_write_ends() {
    let mut saves = Texts::default();
    saves.hold(SLIDE);
    let pause = saves.typed(SLIDE, "new", "stored", PAUSE).wake_in.unwrap();
    assert_eq!(saves.free(SLIDE), Step::default());
    token(&saves.woken(SLIDE, pause.0), "new");
}

#[test]
fn a_text_put_together_by_the_server_goes_only_where_it_differs() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "mine");
    let step = saves
        .merged(SLIDE, save, "theirs", "theirs and mine")
        .unwrap();
    let save = token(&step, "theirs and mine");
    let step = saves.merged(SLIDE, save, "all", "all").unwrap();
    assert_eq!(step.end, Some(End::Stored("all")));
}

#[test]
fn a_reading_says_what_the_server_has_and_what_is_still_wanted() {
    let mut saves = Texts::default();
    saves.read(SLIDE, "theirs", "theirs");
    assert!(saves.is_empty(), "nobody wrote anything");
    let save = sent(&mut saves, "mine");
    answer(&mut saves, save, SaveOutcome::Failed);
    let step = saves.read(SLIDE, "mine", "mine");
    let taken = Some(End::Stored("mine"));
    assert_eq!(step.end, taken, "it was taken after all");
}

#[test]
fn a_reading_shows_that_the_server_answers_again() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "mine");
    answer(&mut saves, save, SaveOutcome::Failed);
    token(&saves.read(SLIDE, "theirs", "both"), "both");
    // Nothing failed: what is being typed waits for its pause.
    let mut saves = Texts::default();
    let pause = saves.typed(SLIDE, "mine", "stored", PAUSE).wake_in.unwrap();
    assert_eq!(saves.read(SLIDE, "theirs", "both"), Step::default());
    token(&saves.woken(SLIDE, pause.0), "both");
}

#[test]
fn a_failure_of_a_text_the_server_was_seen_to_have_is_no_failure() {
    let mut saves = Texts::default();
    let save = sent(&mut saves, "mine");
    saves.read(SLIDE, "mine", "mine");
    let step = answer(&mut saves, save, SaveOutcome::Failed);
    assert_eq!(step.end, Some(End::Stored("mine")));
}

#[test]
fn what_waits_longest_goes_first() {
    let mut saves = Texts::default();
    for key in [3, 1, 2] {
        saves.typed(key, "new", "stored", PAUSE);
    }
    saves.go(1);
    assert_eq!(saves.waiting(), [3, 2]);
}

#[test]
fn an_error_says_whether_the_text_may_go_again() {
    let status = |code| ApiError::Status(code, String::new());
    let outcomes = [401, 403, 404, 408, 409, 422, 429, 500, 503].map(status);
    let outcomes = outcomes.each_ref().map(SaveOutcome::of_error);
    use SaveOutcome::{Failed, Gone, Refused};
    assert_eq!(
        outcomes,
        [Failed, Failed, Gone, Failed, Refused, Refused, Failed, Failed, Failed]
    );
    let unreadable = ApiError::NotFound(String::new());
    assert_eq!(SaveOutcome::of_error(&unreadable), Gone);
}
