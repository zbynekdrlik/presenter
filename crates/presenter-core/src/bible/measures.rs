//! Lengths of the Bible in metres (#1129): finds "sto lakťov" or "two cubits
//! and a half" in a text and says what it is in metres. Pure and data-free: the
//! study page calls it on the text it shows.
//!
//! A length is a number and a unit; a unit alone counts only where it can be
//! nothing else ("na jeden lakeť", "a cubit"), because "dlaň" is a hand and
//! "trstina" a reed. A number whose unit the verse leaves out ("sto lakťov dlhý
//! a päťdesiat široký") counts beside a word for a dimension.

use super::places::{words, PlaceLanguage};

/// The owner's cubit (25.12.2026).
const CUBIT: f64 = 0.45;
const SPAN: f64 = CUBIT / 2.0;
const HAND: f64 = CUBIT / 6.0;
/// Ezekiel's temple is measured by "a cubit and a hand" (Ezek 40:5).
const LONG_CUBIT: f64 = CUBIT + HAND;
const REED: f64 = LONG_CUBIT * 6.0;
const FATHOM: f64 = 1.85;
const STADIUM: f64 = 185.0;
const MILE: f64 = 1480.0;

/// A length in a text: its bytes and what to read in their place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measure {
    pub start: usize,
    pub end: usize,
    pub metric: String,
}

/// Whether the chapter counts in Ezekiel's longer cubit.
pub fn long_cubit(book: &str, chapter: u16) -> bool {
    book == "EZK" && (40..=48).contains(&chapter)
}

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Cubit,
    Span,
    Hand,
    Reed,
    Fathom,
    Stadium,
    Mile,
}

struct Reader<'a> {
    text: &'a str,
    words: Vec<&'a str>,
    lower: Vec<String>,
    language: PlaceLanguage,
    cubit: f64,
    long: bool,
}

/// Every length of `text`, in its order; none overlap.
pub fn measures(text: &str, language: PlaceLanguage, long: bool) -> Vec<Measure> {
    let words = words(text);
    let reader = Reader {
        text,
        lower: words.iter().map(|word| word.to_lowercase()).collect(),
        words,
        language,
        cubit: if long { LONG_CUBIT } else { CUBIT },
        long,
    };
    reader.read()
}

impl Reader<'_> {
    fn read(&self) -> Vec<Measure> {
        let mut found = Vec::new();
        let mut at = 0;
        while at < self.words.len() {
            match self.measure(at) {
                Some((next, metric)) => {
                    found.push((at, next, metric));
                    at = next;
                }
                None => at += 1,
            }
        }
        if !found.is_empty() {
            self.add_without_unit(&mut found);
        }
        found
            .into_iter()
            .map(|(from, next, metric)| Measure {
                start: self.start(from),
                end: self.end(next - 1),
                metric,
            })
            .collect()
    }

    fn start(&self, at: usize) -> usize {
        // `words` hands out slices of `text`: their offset is their place.
        self.words[at].as_ptr() as usize - self.text.as_ptr() as usize
    }

    fn end(&self, at: usize) -> usize {
        self.start(at) + self.words[at].len()
    }

    /// Only spaces between word `at` and the one before it.
    fn joined(&self, at: usize) -> bool {
        at > 0
            && at < self.words.len()
            && self.text[self.end(at - 1)..self.start(at)]
                .chars()
                .all(char::is_whitespace)
    }

    fn word(&self, at: usize) -> &str {
        self.lower.get(at).map_or("", String::as_str)
    }

    fn slovak(&self) -> bool {
        self.language == PlaceLanguage::Slovak
    }

    fn metres(&self, unit: Unit) -> f64 {
        match unit {
            Unit::Cubit => self.cubit,
            Unit::Span => SPAN,
            Unit::Hand => HAND,
            Unit::Reed => REED,
            Unit::Fathom => FATHOM,
            Unit::Stadium => STADIUM,
            Unit::Mile => MILE,
        }
    }

    /// A length that begins at word `at`: the word after it and its metres.
    fn measure(&self, at: usize) -> Option<(usize, String)> {
        if self.of_a_life(at) {
            return None;
        }
        if let Some(adjective) = self.adjective(at) {
            return Some((at + 1, adjective));
        }
        let Some((next, number)) = self.number(at) else {
            return self.unit_alone(at);
        };
        if self.joined(next) {
            if let Some(unit) = self.unit(next) {
                let (next, length) = self.with_rest(next + 1, unit, number * self.metres(unit));
                return Some((next, self.said(length)));
            }
            // "dvadsaťpäť alebo tridsať honov"
            if matches!(self.word(next), "alebo" | "až" | "or") && self.joined(next + 1) {
                let (last, second) = self.number(next + 1)?;
                let unit = self.unit(last).filter(|_| self.joined(last))?;
                let metres = self.metres(unit);
                let said = format!(
                    "{} {} {}",
                    self.said(number * metres),
                    self.words[next],
                    self.said(second * metres)
                );
                return Some((last + 1, said));
            }
        }
        None
    }

    /// "Who can add a cubit to his life?" (Matt 6:27) is no length to convert.
    fn of_a_life(&self, at: usize) -> bool {
        // Both words: "Postavil dom, sto lakťov dlhý" builds a house.
        let near = at.saturating_sub(12)..at + 7;
        let said = |stems: &[&str]| {
            (near.clone()).any(|at| stems.iter().any(|stem| self.word(at).starts_with(stem)))
        };
        (at..at + 3).any(|near| self.unit(near) == Some(Unit::Cubit))
            && said(&["prid", "predĺž", "add"])
            && said(&["živo", "vek", "postav", "life", "stature"])
    }

    /// "päťlakťové" → "2,25-metrové".
    fn adjective(&self, at: usize) -> Option<String> {
        if !self.slovak() {
            return None;
        }
        let (number, ending) = self.word(at).split_once("lakťov")?;
        let number = slovak_number(number)?;
        if ending.is_empty() || number == 0.0 {
            return None;
        }
        Some(format!(
            "{}-metrov{ending}",
            self.digits(number * self.cubit, 2)
        ))
    }

    /// A unit without a number: one of it, where the word can be nothing else.
    fn unit_alone(&self, at: usize) -> Option<(usize, String)> {
        let unit = self.unit(at)?;
        let alone = match unit {
            Unit::Cubit => {
                // Ezek 43:13 says what the longer cubit is.
                matches!(self.word(at), "lakeť" | "lakťa")
                    && !(self.long && matches!(self.word(at + 1), "dlhší" | "dlhý"))
            }
            Unit::Span | Unit::Hand => {
                self.slovak()
                    && matches!(self.word(at), "piaď" | "dlaň")
                    && at > 0
                    && self.word(at - 1) == "na"
                    && self.dimension_near(at - 1, at + 1)
            }
            _ => false,
        };
        if !alone {
            return None;
        }
        let (next, length) = self.with_rest(at + 1, unit, self.metres(unit));
        Some((next, self.said(length)))
    }

    /// A word for a dimension right after `next`, or up to two words before `at`.
    fn dimension_near(&self, at: usize, next: usize) -> bool {
        self.joined(next) && self.dimension(next)
            || (at >= 1 && self.joined(at) && self.dimension(at - 1))
            || (at >= 2 && self.joined(at) && self.joined(at - 1) && self.dimension(at - 2))
    }

    /// "a pol", "a piaď", "and a half", "and a span" after a unit.
    fn with_rest(&self, next: usize, unit: Unit, length: f64) -> (usize, f64) {
        let and = if self.slovak() { "a" } else { "and" };
        if self.word(next) != and || !self.joined(next) || !self.joined(next + 1) {
            return (next, length);
        }
        let mut at = next + 1;
        if !self.slovak() && matches!(self.word(at), "a" | "an") && self.joined(at + 1) {
            at += 1;
        }
        let half = if self.slovak() { "pol" } else { "half" };
        if self.word(at) == half && !(self.joined(at + 1) && self.unit(at + 1).is_some()) {
            return (at + 1, length + self.metres(unit) / 2.0);
        }
        let (at, number) = match self.number(at) {
            Some((after, number)) if self.joined(after) => (after, number),
            _ => (at, 1.0),
        };
        match self.unit(at) {
            Some(rest) if unit == Unit::Cubit && matches!(rest, Unit::Span | Unit::Hand) => {
                // The longer cubit has the hand in it already.
                let more = if self.long {
                    0.0
                } else {
                    number * self.metres(rest)
                };
                (at + 1, length + more)
            }
            _ => (next, length),
        }
    }

    /// The numbers beside a dimension whose unit the verse does not repeat.
    fn add_without_unit(&self, found: &mut Vec<(usize, usize, String)>) {
        let mut added = Vec::new();
        let mut at = 0;
        while at < self.words.len() {
            if let Some((_, next, _)) = found.iter().find(|(from, ..)| *from == at) {
                at = *next;
                continue;
            }
            let Some((next, number)) = self.number(at) else {
                at += 1;
                continue;
            };
            let after = self.joined(next) && self.dimension(next);
            // "šírka päťdesiat, …": nothing counted follows the number.
            let before = at > 0
                && self.joined(at)
                && self.dimension_noun(at - 1)
                && (!self.joined(next) || matches!(self.word(next), "a" | "and"));
            if number > 1.0 && (after || before) {
                added.push((at, next, self.said(number * self.cubit)));
            }
            at = next;
        }
        found.extend(added);
        found.sort_by_key(|(from, ..)| *from);
    }

    fn dimension_noun(&self, at: usize) -> bool {
        let nouns: &[&str] = if self.slovak() {
            &["dĺžk", "šírk", "výšk", "hĺbk", "hrúbk"]
        } else {
            &["length", "breadth", "width", "height", "depth"]
        };
        nouns.iter().any(|noun| self.word(at).starts_with(noun))
    }

    fn dimension(&self, at: usize) -> bool {
        let word = self.word(at);
        self.dimension_noun(at)
            || if self.slovak() {
                let stems = ["dlh", "širok", "vysok", "hlbok", "hrub"];
                stems.iter().any(|stem| word.starts_with(stem))
            } else {
                matches!(word, "long" | "broad" | "wide" | "high" | "deep" | "thick")
            }
    }

    fn unit(&self, at: usize) -> Option<Unit> {
        let word = self.word(at);
        if !self.slovak() {
            return Some(match word {
                "cubit" | "cubits" => Unit::Cubit,
                "span" | "spans" => Unit::Span,
                "reed" | "reeds" => Unit::Reed,
                "fathoms" => Unit::Fathom,
                "furlongs" => Unit::Stadium,
                "mile" | "miles" => Unit::Mile,
                _ => return None,
            });
        }
        Some(match word {
            "lakeť" | "lakťa" | "lakťu" | "lakte" | "lakťov" | "lakťom" | "lakťami" | "lakťoch" => {
                Unit::Cubit
            }
            "piaď" | "piade" | "piadí" => Unit::Span,
            "dlaň" | "dlane" | "dlaní" => Unit::Hand,
            "trstina" | "trstinu" | "trstiny" | "trstín" => Unit::Reed,
            "siah" | "siahy" => Unit::Fathom,
            // "desať honov vinice" is a field.
            "honov" | "hony" if self.word(at + 1) != "vinice" => Unit::Stadium,
            "stádií" | "štádií" | "stadií" => Unit::Stadium,
            "míľu" | "míle" | "míľ" => Unit::Mile,
            _ => return None,
        })
    }

    /// The number that begins at word `at` and the word after it.
    fn number(&self, at: usize) -> Option<(usize, f64)> {
        let mut sum = Sum::default();
        let mut next = at;
        while next < self.words.len() && (next == at || self.joined(next)) {
            let word = self.word(next);
            let read = if self.slovak() {
                sum.add_slovak(word)
            } else {
                // "a cubit", "an hundred"; "forty and four".
                let one = matches!(word, "a" | "an")
                    && next == at
                    && self.joined(next + 1)
                    && (self.unit(next + 1).is_some()
                        || matches!(self.word(next + 1), "hundred" | "thousand"));
                let and = word == "and"
                    && next > at
                    && self.joined(next + 1)
                    && english(self.word(next + 1)).is_some();
                one || and || english(word).is_some_and(|value| sum.add(value))
            };
            if !read {
                break;
            }
            next += 1;
        }
        let mut number = sum.value();
        if next == at {
            return self.half(at);
        }
        if number == 0.0 {
            number = 1.0; // "a", "an"
        }
        // "dva a pol lakťa"
        let and = if self.slovak() { "a" } else { "and" };
        if self.word(next) == and && self.joined(next) && self.joined(next + 1) {
            if let Some((after, half)) = self.half(next + 1).filter(|(_, half)| *half < 1.0) {
                return Some((after, number + half));
            }
        }
        Some((next, number))
    }

    /// "pol", "poldruha", "pol druha"; "half a", "a half", "half".
    fn half(&self, at: usize) -> Option<(usize, f64)> {
        if self.slovak() {
            return match self.word(at) {
                "poldruha" => Some((at + 1, 1.5)),
                "pol" if self.word(at + 1) == "druha" => Some((at + 2, 1.5)),
                "pol" => Some((at + 1, 0.5)),
                _ => None,
            };
        }
        let from = at + usize::from(matches!(self.word(at), "a" | "an"));
        (self.word(from) == "half").then(|| {
            let article = matches!(self.word(from + 1), "a" | "an");
            (from + 1 + usize::from(article), 0.5)
        })
    }

    /// "45 cm", "22,5 m", "11,25 km".
    fn said(&self, metres: f64) -> String {
        if metres < 0.995 {
            format!("{} cm", self.digits(metres * 100.0, 1))
        } else if metres < 1000.0 {
            format!("{} m", self.digits(metres, 2))
        } else {
            format!("{} km", self.digits(metres / 1000.0, 2))
        }
    }

    fn digits(&self, value: f64, places: usize) -> String {
        // A hair up: 2.925 is stored a little below and must not round down.
        let text = format!("{:.places$}", value + 1e-9);
        let text = if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.')
        } else {
            &text
        };
        if self.slovak() {
            text.replace('.', ",")
        } else {
            text.to_string()
        }
    }
}

/// A number put together from its words or, in Slovak, their parts.
#[derive(Default, Clone, Copy)]
struct Sum {
    thousands: f64,
    rest: f64,
}

impl Sum {
    fn add(&mut self, value: f64) -> bool {
        if value == 1000.0 {
            self.thousands += self.rest.max(1.0) * 1000.0;
            self.rest = 0.0;
        } else if value == 100.0 {
            self.rest = self.rest.max(1.0) * 100.0;
        } else {
            self.rest += value;
        }
        true
    }

    fn add_slovak(&mut self, word: &str) -> bool {
        let mut sum = *self;
        let mut left = word;
        while !left.is_empty() {
            let part = SLOVAK
                .iter()
                .filter_map(|(form, value)| Some((left.strip_prefix(form)?, *value)))
                .min_by_key(|(left, _)| left.len());
            let Some((after, value)) = part else {
                return false;
            };
            sum.add(value);
            left = after;
        }
        *self = sum;
        !word.is_empty()
    }

    fn value(self) -> f64 {
        self.thousands + self.rest
    }
}

fn slovak_number(word: &str) -> Option<f64> {
    let mut sum = Sum::default();
    sum.add_slovak(word).then(|| sum.value())
}

/// The parts of Slovak numbers, in the cases a length stands in.
const SLOVAK: &[(&str, f64)] = &[
    ("jeden", 1.0),
    ("jedna", 1.0),
    ("jednu", 1.0),
    ("jednej", 1.0),
    ("jedného", 1.0),
    ("dva", 2.0),
    ("dve", 2.0),
    ("dvoch", 2.0),
    ("dvom", 2.0),
    ("tri", 3.0),
    ("troch", 3.0),
    ("trom", 3.0),
    ("štyri", 4.0),
    ("štyroch", 4.0),
    ("štyrom", 4.0),
    ("päť", 5.0),
    ("piatich", 5.0),
    ("piatim", 5.0),
    ("šesť", 6.0),
    ("šiestich", 6.0),
    ("šiestim", 6.0),
    ("sedem", 7.0),
    ("siedmich", 7.0),
    ("siedmim", 7.0),
    ("osem", 8.0),
    ("ôsmich", 8.0),
    ("ôsmim", 8.0),
    ("deväť", 9.0),
    ("deviatich", 9.0),
    ("deviatim", 9.0),
    ("desať", 10.0),
    ("desiatich", 10.0),
    ("desiatim", 10.0),
    ("jedenásť", 11.0),
    ("jedenástich", 11.0),
    ("dvanásť", 12.0),
    ("dvanástich", 12.0),
    ("trinásť", 13.0),
    ("trinástich", 13.0),
    ("štrnásť", 14.0),
    ("štrnástich", 14.0),
    ("pätnásť", 15.0),
    ("pätnástich", 15.0),
    ("šestnásť", 16.0),
    ("šestnástich", 16.0),
    ("sedemnásť", 17.0),
    ("sedemnástich", 17.0),
    ("osemnásť", 18.0),
    ("osemnástich", 18.0),
    ("devätnásť", 19.0),
    ("devätnástich", 19.0),
    ("dvadsať", 20.0),
    ("dvadsiatich", 20.0),
    ("dvadsiatim", 20.0),
    ("tridsať", 30.0),
    ("tridsiatich", 30.0),
    ("tridsiatim", 30.0),
    ("štyridsať", 40.0),
    ("štyridsiatich", 40.0),
    ("päťdesiat", 50.0),
    ("päťdesiatich", 50.0),
    ("šesťdesiat", 60.0),
    ("šesťdesiatich", 60.0),
    ("sedemdesiat", 70.0),
    ("osemdesiat", 80.0),
    ("deväťdesiat", 90.0),
    ("sto", 100.0),
    ("tisíc", 1000.0),
    ("tisíce", 1000.0),
];

fn english(word: &str) -> Option<f64> {
    Some(match word {
        "one" => 1.0,
        "two" => 2.0,
        "three" => 3.0,
        "four" => 4.0,
        "five" => 5.0,
        "six" => 6.0,
        "seven" => 7.0,
        "eight" => 8.0,
        "nine" => 9.0,
        "ten" => 10.0,
        "eleven" => 11.0,
        "twelve" => 12.0,
        "thirteen" => 13.0,
        "fourteen" => 14.0,
        "fifteen" => 15.0,
        "sixteen" => 16.0,
        "seventeen" => 17.0,
        "eighteen" => 18.0,
        "nineteen" => 19.0,
        "twenty" => 20.0,
        "thirty" => 30.0,
        "forty" => 40.0,
        "fifty" => 50.0,
        "sixty" | "threescore" => 60.0,
        "seventy" => 70.0,
        "eighty" | "fourscore" => 80.0,
        "ninety" => 90.0,
        "hundred" => 100.0,
        "thousand" => 1000.0,
        _ => return None,
    })
}

#[cfg(test)]
#[path = "measures_tests.rs"]
mod tests;
