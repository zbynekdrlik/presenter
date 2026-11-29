//! "Čísla a mená" of the interpreter display (#852 spec §8.2, the bottom of
//! the right column): the numbers and the capitalised names of the last few
//! closed sentences, so an interpreter who missed "Romans eight, verse
//! thirty-seven" or "Habakkuk" reads them back at a glance. Pure, host-tested
//! (`cargo test --lib` in `crates/presenter-ui`).
//!
//! - A number is a token with a digit ("3:16", "1,000", "12th" stays as typed)
//!   or a run of English number words ("thirty-seven", "two hundred") turned
//!   into digits.
//! - A name is a capitalised word that does NOT start its sentence (a
//!   sentence's first word is capitalised by grammar, not because it is a
//!   name), never "I" or its contractions.
//! - Items keep the order they were said in, each once (its LAST place), and
//!   only the newest [`STRIP_MAX_ITEMS`] remain.

/// Closed sentences the strip reads (the newest ones).
pub const STRIP_SENTENCES: usize = 3;
/// Items shown at most.
pub const STRIP_MAX_ITEMS: usize = 8;

/// The strip of the given sentences (oldest first; only the newest
/// [`STRIP_SENTENCES`] are read).
pub fn numbers_and_names<S: AsRef<str>>(sentences: &[S]) -> Vec<String> {
    let start = sentences.len().saturating_sub(STRIP_SENTENCES);
    let mut items: Vec<String> = Vec::new();
    for sentence in &sentences[start..] {
        for item in sentence_items(sentence.as_ref()) {
            items.retain(|held| held != &item);
            items.push(item);
        }
    }
    let cut = items.len().saturating_sub(STRIP_MAX_ITEMS);
    items.split_off(cut)
}

/// One sentence's items in spoken order.
fn sentence_items(sentence: &str) -> Vec<String> {
    let words: Vec<&str> = sentence.split_whitespace().collect();
    let mut items = Vec::new();
    let mut number = NumberWords::default();
    // the word before the current one: a lone "one" is a number only after
    // a reference word or a name ("Romans one", "verse one")
    let mut previous: Option<&str> = None;
    let mut first = true;
    for raw in &words {
        let word = trim_punctuation(raw);
        if word.is_empty() {
            continue;
        }
        let lower = word.to_lowercase();
        if number.is_idle() {
            number.context = previous.is_some_and(|p| is_reference_context(p, first));
        }
        if let Some(finished) = number.push(&lower) {
            items.extend(finished);
            if ends_a_phrase(raw) {
                items.extend(number.take());
            }
        } else {
            items.extend(number.take());
            let digits = word.chars().any(|c| c.is_ascii_digit());
            if digits || (previous.is_some() && is_name(word)) {
                items.push(word.to_string());
            }
        }
        first = previous.is_none();
        previous = Some(word);
    }
    items.extend(number.take());
    items
}

/// `word` (the one before a number) makes a lone "one" a number: a reference
/// word, or a name that is not the sentence's first word.
fn is_reference_context(word: &str, was_first: bool) -> bool {
    const REFERENCE: [&str; 6] = ["chapter", "chapters", "verse", "verses", "psalm", "number"];
    REFERENCE.contains(&word.to_lowercase().as_str()) || (!was_first && is_name(word))
}

/// A comma, a full stop … after a word ends a spoken number ("eight, verse").
fn ends_a_phrase(raw: &str) -> bool {
    raw.ends_with([',', '.', ';', ':', '!', '?'])
}

fn trim_punctuation(raw: &str) -> &str {
    raw.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’'))
        .trim_matches(|c: char| c == '\'' || c == '’')
}

fn is_name(word: &str) -> bool {
    let mut chars = word.chars();
    let starts_upper = chars.next().is_some_and(char::is_uppercase);
    let pronoun = word == "I" || word.starts_with("I'") || word.starts_with("I’");
    starts_upper && !pronoun && word.chars().any(char::is_lowercase)
}

/// A run of English number words being read: "thirty-seven" = 37, "two
/// hundred and five" = 205.
/// A lone "one" / "zero" ("no one", "one of them", "One day") is a number
/// only after a reference word or a name ([`is_reference_context`]).
#[derive(Debug, Default)]
struct NumberWords {
    total: u64,
    current: u64,
    /// Number parts read ("thirty-seven" is two).
    parts: usize,
    /// Every part so far was "one" / "zero".
    only_ones: bool,
    /// The word before the run makes a lone "one" a number.
    context: bool,
}

impl NumberWords {
    fn is_idle(&self) -> bool {
        self.parts == 0
    }

    /// Take `word` into the number: `None` when it is no number word, else
    /// the number it finished first, if any ("one two" is two numbers, while
    /// "thirty seven" and "two hundred and five" are one).
    fn push(&mut self, word: &str) -> Option<Option<String>> {
        if word == "and" {
            return (self.parts > 0).then_some(None);
        }
        let values: Option<Vec<NumberWord>> = word.split('-').map(number_word).collect();
        let values = values?;
        let mut finished = None;
        for value in values {
            match value {
                NumberWord::Small(n) => {
                    if !self.continues_with(n) {
                        let context = self.context;
                        finished = self.take();
                        self.context = context;
                    }
                    self.only_ones = (self.parts == 0 || self.only_ones) && n <= 1;
                    self.current = self.current.saturating_add(n);
                }
                NumberWord::Hundred => {
                    self.only_ones = false;
                    self.current = self.current.max(1).saturating_mul(100);
                }
                NumberWord::Scale(n) => {
                    self.only_ones = false;
                    let scaled = self.current.max(1).saturating_mul(n);
                    self.total = self.total.saturating_add(scaled);
                    self.current = 0;
                }
            }
            self.parts += 1;
        }
        Some(finished)
    }

    /// `n` (below 100) adds to the number read so far: after nothing, a
    /// hundred / thousand, or a bare ten ("thirty" + "seven").
    fn continues_with(&self, n: u64) -> bool {
        let last_two = self.current % 100;
        self.parts == 0
            || (last_two == 0 && (self.current > 0 || self.total > 0))
            || (last_two >= 20 && last_two % 10 == 0 && n < 10)
    }

    fn take(&mut self) -> Option<String> {
        let read = std::mem::take(self);
        let lone_one = read.parts == 1 && read.only_ones && !read.context;
        (read.parts > 0 && !lone_one).then(|| read.total.saturating_add(read.current).to_string())
    }
}

#[derive(Debug, Clone, Copy)]
enum NumberWord {
    Small(u64),
    Hundred,
    Scale(u64),
}

fn number_word(word: &str) -> Option<NumberWord> {
    const SMALL: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    if let Some(n) = SMALL.iter().position(|w| *w == word) {
        return Some(NumberWord::Small(n as u64));
    }
    if let Some(n) = TENS.iter().position(|w| *w == word) {
        return Some(NumberWord::Small((n as u64 + 2) * 10));
    }
    match word {
        "hundred" => Some(NumberWord::Hundred),
        "thousand" => Some(NumberWord::Scale(1_000)),
        "million" => Some(NumberWord::Scale(1_000_000)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spoken_reference_becomes_its_numbers_and_the_book_a_name() {
        let strip = numbers_and_names(&["Turn with me to Romans eight, verse thirty-seven."]);
        assert_eq!(strip, ["Romans", "8", "37"]);
    }

    #[test]
    fn number_words_add_up_and_digits_stay_as_said() {
        assert_eq!(
            numbers_and_names(&["He wrote to the twelve tribes."]),
            ["12"]
        );
        assert_eq!(
            numbers_and_names(&["We gave two hundred and five Bibles and 1,000 tracts."]),
            ["205", "Bibles", "1,000"]
        );
        assert_eq!(
            numbers_and_names(&["About three thousand were added, John 3:16 says."]),
            ["3000", "John", "3:16"]
        );
    }

    #[test]
    fn a_lone_one_is_a_number_only_after_a_reference_word_or_a_name() {
        let none: Vec<String> = Vec::new();
        assert_eq!(numbers_and_names(&["One day he came."]), none);
        assert_eq!(numbers_and_names(&["Not one of them stayed."]), none);
        assert_eq!(numbers_and_names(&["There is no one like him."]), none);
        assert_eq!(
            numbers_and_names(&["Open Romans one, verse one."]),
            ["Romans", "1"],
            "the second 1 is the same item"
        );
        assert_eq!(numbers_and_names(&["Read chapter one now."]), ["1"]);
        assert_eq!(
            numbers_and_names(&["Verse one-two."]),
            ["1", "2"],
            "hyphen parts never add up to 3"
        );
        assert_eq!(numbers_and_names(&["Verse twenty-one."]), ["21"]);
        assert_eq!(
            numbers_and_names(&["— Peter said it."]),
            Vec::<String>::new(),
            "the first WORD starts the sentence, a dash is no word"
        );
        let huge = "a hundred hundred hundred hundred hundred hundred hundred hundred hundred hundred hundred.";
        assert_eq!(numbers_and_names(&[huge]), [u64::MAX.to_string()]);
    }

    #[test]
    fn a_lone_and_is_no_number_and_a_sentence_start_is_no_name() {
        assert_eq!(
            numbers_and_names(&["Grace and peace to you."]),
            Vec::<String>::new()
        );
        assert_eq!(
            numbers_and_names(&["Paul says I'm sure, and I know Peter."]),
            ["Peter"],
            "the first word and the pronoun are not names"
        );
    }

    #[test]
    fn only_the_newest_sentences_count_and_a_repeat_moves_to_its_last_place() {
        let sentences = [
            "Moses led them.",
            "Then came Joshua.",
            "Paul wrote to Timothy.",
            "Timothy was young, and Joshua was old.",
        ];
        assert_eq!(
            numbers_and_names(&sentences),
            ["Timothy", "Joshua"],
            "only the newest three sentences are read"
        );
        assert_eq!(
            numbers_and_names(&["We read Mark one two, then chapter thirty seven."]),
            ["Mark", "1", "2", "37"],
            "words that cannot add up are separate numbers"
        );
        let digits = ["See 1 2 3 4 5 6 7 8 9 10 now."];
        let strip = numbers_and_names(&digits);
        assert_eq!(strip.len(), STRIP_MAX_ITEMS);
        assert_eq!(
            strip.first().map(String::as_str),
            Some("3"),
            "the oldest go"
        );
        assert_eq!(strip.last().map(String::as_str), Some("10"));
    }
}
