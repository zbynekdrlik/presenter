//! Which of several answers to the same question a page shows. The reads and
//! changes of one thing overlap, and the network brings them in any order.

/// Numbers the questions: an answer is shown unless a newer one already is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Newest {
    asked: u64,
    shown: u64,
}

impl Newest {
    /// The number of a question that is sent now.
    pub fn ask(&mut self) -> u64 {
        self.asked += 1;
        self.asked
    }

    /// Whether the answer to question `number` is to be shown.
    pub fn is_newest(&mut self, number: u64) -> bool {
        let newest = number > self.shown;
        if newest {
            self.shown = number;
        }
        newest
    }

    /// What was asked before now is no news any more, whenever it is answered.
    pub fn outdate(&mut self) {
        self.shown = self.asked;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_answer_never_replaces_a_newer_one() {
        let mut answers = Newest::default();
        let (first, second, third) = (answers.ask(), answers.ask(), answers.ask());
        assert!(answers.is_newest(second));
        assert!(!answers.is_newest(first));
        assert!(answers.is_newest(third));
    }

    #[test]
    fn a_question_without_an_answer_holds_nothing_up() {
        let mut answers = Newest::default();
        let lost = answers.ask();
        let next = answers.ask();
        assert!(answers.is_newest(next));
        assert!(!answers.is_newest(lost));
    }

    #[test]
    fn what_was_asked_before_a_change_is_not_shown_after_it() {
        let mut answers = Newest::default();
        let before = answers.ask();
        answers.outdate();
        assert!(!answers.is_newest(before));
        let after = answers.ask();
        assert!(answers.is_newest(after));
    }
}
