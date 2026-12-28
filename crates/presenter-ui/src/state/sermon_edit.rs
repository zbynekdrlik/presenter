//! The text of an open sermon as its page holds it (#1150), pure and
//! host-tested. The rules of the text are the core's
//! (`presenter_core::bible::sermon::Document`), so the page and the server's
//! slides never disagree.

use presenter_core::bible::running_text::capitals;
use presenter_core::bible::sermon::{empty_slide_after, merged, Block, Document, Place};
use presenter_core::matching::matches;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveState {
    Saved,
    Saving,
    Error,
}

impl SaveState {
    pub fn key(self) -> &'static str {
        match self {
            Self::Saved => "saved",
            Self::Saving => "saving",
            Self::Error => "error",
        }
    }
}

/// The texts sent while the network is away; the older ones are forgotten.
const MOST_SENT: usize = 20;

/// The preacher's text, and what the server has of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SermonDraft {
    text: String,
    stored: String,
    /// Sent on `stored` without an answer: the server may have any of them.
    sent: Vec<String>,
    /// The server does not take this text (a slide is too long).
    refused: Option<String>,
}

impl SermonDraft {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_unsaved(&self) -> bool {
        self.text != self.stored || self.sent.iter().any(|sent| *sent != self.text)
    }

    /// The text the server has; `None` while it may have another one that was
    /// sent.
    pub fn on_server(&self) -> Option<&str> {
        self.sent.is_empty().then_some(self.stored.as_str())
    }

    /// The last text the server is known to have had.
    pub fn stored(&self) -> &str {
        &self.stored
    }

    pub fn write(&mut self, text: String) {
        self.text = text;
    }

    /// The text goes out now.
    pub fn send(&mut self) -> String {
        self.refused = None;
        self.sent.retain(|sent| *sent != self.text);
        self.sent.push(self.text.clone());
        if self.sent.len() > MOST_SENT {
            self.sent.remove(0);
        }
        self.text.clone()
    }

    /// The server answered: what was sent is `stored` now.
    pub fn answered(&mut self) {
        self.sent.clear();
    }

    /// The server refused `text`: it does not have it.
    pub fn refuse(&mut self, text: String) {
        self.sent.retain(|sent| *sent != text);
        self.refused = Some(text);
    }

    /// This very text was refused: only the preacher sends it again.
    pub fn is_refused(&self) -> bool {
        self.refused.as_ref() == Some(&self.text)
    }

    /// The server's text: ours, or one another device wrote. Then what both
    /// wrote stays, line by line; of one line this page's. `true` = another
    /// device's words came into unsaved ones.
    pub fn follow(&mut self, theirs: &str) -> bool {
        if theirs == self.stored {
            return false;
        }
        // The answers to what was sent may have got lost: `theirs` is one of
        // those texts, or was written on one, or on what was stored before.
        let known = std::iter::once(&self.stored).chain(&self.sent);
        let base = known
            .min_by_key(|known| distance(known, theirs))
            .cloned()
            .unwrap_or_default();
        // They were stored before this text, or the server refuses them now.
        self.sent.clear();
        let both = self.text != base && theirs != base;
        let is_refused = self.is_refused();
        self.text = merged(&base, &self.text, theirs);
        self.refused = is_refused.then(|| self.text.clone());
        self.stored = theirs.to_string();
        both
    }
}

/// How many lines only one of the texts has; 0 = the same text.
fn distance(a: &str, b: &str) -> usize {
    if a == b {
        return 0;
    }
    let a: Vec<&str> = a.split('\n').collect();
    let b: Vec<&str> = b.split('\n').collect();
    a.len() + b.len() - 2 * matches(&a, &b).iter().flatten().count()
}

/// One change of the text, for Späť.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextChange {
    pub before: String,
    pub after: String,
}

impl TextChange {
    /// `now` without the change; what was written since stays.
    pub fn undone(&self, now: &str) -> String {
        merged(&self.after, &self.before, now)
    }
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The byte of `text` before which `caret` UTF-16 units stand: a text field
/// counts in units.
fn byte_of(text: &str, caret: usize) -> usize {
    let mut left = caret;
    for (byte, c) in text.char_indices() {
        if left < c.len_utf16() {
            return byte;
        }
        left -= c.len_utf16();
    }
    text.len()
}

/// Where a caret of `old` stands in `new`, in UTF-16 units: it stays with the
/// text around it when another device's change arrives.
pub fn caret_in(old: &str, new: &str, caret: usize) -> usize {
    let at = byte_of(old, caret);
    let head: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(old, new)| old == new)
        .map(|(c, _)| c.len_utf8())
        .sum();
    if at <= head {
        return caret;
    }
    let tail: usize = old[head..]
        .chars()
        .rev()
        .zip(new[head..].chars().rev())
        .take_while(|(old, new)| old == new)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let after = old.len() - at;
    let now = if after <= tail {
        new.len() - after
    } else {
        in_its_line(old, new, at).unwrap_or(new.len() - tail)
    };
    units(&new[..now])
}

/// The byte of `new` where the byte `at` of `old` is, when its line stayed:
/// something changed both above and under it.
fn in_its_line(old: &str, new: &str, at: usize) -> Option<usize> {
    let above = &old[..at];
    let line = above.matches('\n').count();
    let column = at - above.rfind('\n').map_or(0, |end| end + 1);
    let lines = |text: &'_ str| -> Vec<String> { text.split('\n').map(str::to_string).collect() };
    let now = lines(new);
    let stayed = matches(&now, &lines(old));
    let to = stayed.iter().position(|was| *was == Some(line))?;
    let over: usize = now[..to].iter().map(|line| line.len() + 1).sum();
    Some(over + column)
}

/// "+ Prázdny slajd" with the caret (UTF-16 units) in `text`: where to insert
/// (units), and what.
pub fn empty_slide_at(text: &str, caret: usize) -> (usize, String) {
    let (at, inserted) = empty_slide_after(text, byte_of(text, caret));
    (units(&text[..at]), inserted)
}

/// One row of the sermon to read and to order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// An empty slide.
    Empty,
    /// The preacher's own words.
    Own(String),
    /// Verses of the text's place `index`; an empty slide or own words inside
    /// it part it in several pieces, only the first of them names it.
    Verses {
        index: usize,
        first: bool,
        place: Place,
        text: String,
    },
}

/// How much of the preacher's own words names them in the order.
const NAME_CHARS: usize = 60;

impl Piece {
    pub fn name(&self) -> String {
        match self {
            Self::Empty => "prázdny slajd".to_string(),
            Self::Own(text) => {
                let words = capitals(text);
                let mut words = words.split_whitespace().collect::<Vec<_>>().join(" ");
                if let Some((cut, _)) = words.char_indices().nth(NAME_CHARS) {
                    words.truncate(cut);
                    words.push('…');
                }
                words
            }
            Self::Verses {
                place, first: true, ..
            } => place.line(),
            Self::Verses { place, .. } => format!("{} – ďalej", place.line()),
        }
    }
}

/// The rows, one for every piece `Document::ordered` moves.
pub fn pieces(document: &Document) -> Vec<Piece> {
    let mut named = vec![false; document.places.len()];
    let piece = |blocks: &[Block]| match blocks.first()? {
        Block::Empty => Some(Piece::Empty),
        Block::Own(text) => Some(Piece::Own(text.clone())),
        Block::Verses { place: index, .. } => {
            let texts: Vec<&str> = blocks
                .iter()
                .filter_map(|block| match block {
                    Block::Verses { text, .. } => Some(text.trim()),
                    _ => None,
                })
                .filter(|text| !text.is_empty())
                .collect();
            Some(Piece::Verses {
                index: *index,
                first: !std::mem::replace(named.get_mut(*index)?, true),
                place: document.places.get(*index)?.clone(),
                text: texts.join("\n\n"),
            })
        }
    };
    document
        .pieces()
        .into_iter()
        .filter_map(|blocks| document.blocks.get(blocks))
        .filter_map(piece)
        .collect()
}

/// For every place of `document` the one of `stored` it is: the same place
/// with the same words. What the server knows about it then still holds.
pub fn known_places(document: &Document, stored: &Document) -> Vec<Option<usize>> {
    let whole = |document: &Document| -> Vec<(Place, String)> {
        let places = document.places.iter().enumerate();
        places
            .map(|(index, place)| (place.clone(), document.place_text(index)))
            .collect()
    };
    let stored = whole(stored);
    let mut taken = vec![false; stored.len()];
    whole(document)
        .iter()
        .map(|place| {
            let found = (0..stored.len()).find(|held| !taken[*held] && stored[*held] == *place)?;
            taken[found] = true;
            Some(found)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(text: &str) -> SermonDraft {
        let mut draft = SermonDraft::default();
        draft.follow(text);
        draft
    }

    #[test]
    fn what_is_typed_is_unsaved_until_its_answer_is_here() {
        let mut held = draft("jeden");
        assert!(!held.is_unsaved());
        held.write("jeden dva".to_string());
        assert!(held.is_unsaved());
        assert_eq!(held.send(), "jeden dva");
        held.write("jeden dva tri".to_string());
        held.follow("jeden dva");
        assert_eq!(held.text(), "jeden dva tri", "typed during the request");
        assert!(held.is_unsaved());
        held.send();
        held.follow("jeden dva tri");
        assert!(!held.is_unsaved());
    }

    #[test]
    fn an_answer_that_got_lost_writes_nothing_twice() {
        let mut held = draft("a");
        held.write("a\nb".to_string());
        held.send();
        // The request failed here, the server has it; more is written, and the
        // next request finds the newer sermon.
        held.write("a\nb\nc".to_string());
        assert!(!held.follow("a\nb"));
        assert_eq!(held.text(), "a\nb\nc");
        // Another device wrote on it meanwhile.
        let mut held = draft("a");
        held.write("a\nb".to_string());
        held.send();
        assert!(!held.follow("a\nb\ntheirs"));
        assert_eq!(held.text(), "a\nb\ntheirs");
        assert!(!held.is_unsaved());
        // It never got there, and another device wrote.
        let mut held = draft("a");
        held.write("a\nb".to_string());
        held.send();
        assert!(held.follow("a\ntheirs"));
        assert_eq!(held.text(), "a\ntheirs\nb");
        assert!(held.is_unsaved());
    }

    #[test]
    fn every_text_sent_without_an_answer_may_be_the_stored_one() {
        // The first one was stored, its answer got lost, the second one was
        // refused because of it.
        let mut held = draft("a");
        held.write("a\nb".to_string());
        held.send();
        held.write("a\nb\nc".to_string());
        held.send();
        assert!(!held.follow("a\nb"));
        assert_eq!(held.text(), "a\nb\nc");
        assert!(held.is_unsaved());
        // Typed back to what was stored before: the server may have it no more.
        let mut held = draft("a");
        held.write("a\nb".to_string());
        held.send();
        held.write("a".to_string());
        assert!(held.is_unsaved());
        held.send();
        held.follow("a\nb");
        assert_eq!(held.text(), "a");
        assert!(held.is_unsaved());
        held.send();
        held.follow("a");
        held.answered();
        assert!(!held.is_unsaved());
        // An answer says all that was sent is over.
        let mut held = draft("a");
        held.write("a\nb".to_string());
        held.send();
        held.write("a".to_string());
        held.send();
        held.follow("a");
        held.answered();
        assert!(!held.is_unsaved());
    }

    #[test]
    fn a_refused_text_is_refused_until_it_is_another_one() {
        let mut held = draft("a");
        held.write("a\nlong".to_string());
        let sent = held.send();
        held.write("a\nl".to_string());
        held.refuse(sent.clone());
        assert!(!held.is_refused(), "shortened meanwhile");
        held.write(sent);
        assert!(held.is_refused());
        // Another device's words do not make it shorter.
        assert!(held.follow("b\na"));
        assert_eq!(held.text(), "b\na\nlong");
        assert!(held.is_refused() && held.is_unsaved());
        held.send();
        assert!(!held.is_refused(), "the preacher's button");
    }

    #[test]
    fn an_older_read_takes_nothing_back() {
        let mut held = draft("a");
        held.write("a\nb".to_string());
        held.send();
        assert!(!held.follow("a"));
        assert_eq!(held.text(), "a\nb");
        held.follow("a\nb");
        assert_eq!(held.text(), "a\nb");
        assert!(!held.is_unsaved());
    }

    #[test]
    fn what_two_devices_wrote_both_stays() {
        let mut held = draft("prvý\n\ndruhý");
        held.follow("prvý\n\ndruhý\n\ntretí");
        assert_eq!(held.text(), "prvý\n\ndruhý\n\ntretí");
        assert!(!held.is_unsaved());
        held.write("prvý!\n\ndruhý\n\ntretí".to_string());
        held.follow("prvý\n\ndruhý\n\ntretí?");
        assert_eq!(held.text(), "prvý!\n\ndruhý\n\ntretí?");
        assert!(held.is_unsaved());
    }

    #[test]
    fn a_change_is_undone_and_what_was_written_since_stays() {
        let change = TextChange {
            before: "a\n\nb\n\nc".to_string(),
            after: "a\n\nc".to_string(),
        };
        assert_eq!(change.undone("a\n\nc"), "a\n\nb\n\nc");
        assert_eq!(change.undone("A\n\nc"), "A\n\nb\n\nc");
    }

    #[test]
    fn the_caret_stays_with_its_words() {
        // Another device wrote above it, under it, and right there.
        assert_eq!(caret_in("a\nč", "nové\na\nč", 3), 8);
        assert_eq!(caret_in("a\nb", "a\nb\nnové", 1), 1);
        assert_eq!(caret_in("a 👍 b", "x a 👍 b", 4), 6);
        // Above and under it at once.
        assert_eq!(caret_in("a\nčo b\nc", "nové\na\nčo b\nC", 5), 10);
        assert_eq!(caret_in("celý text", "", 4), 0);
        assert_eq!(caret_in("", "text", 0), 0);
    }

    #[test]
    fn an_empty_slide_goes_after_the_verses_of_the_caret() {
        let text = "Ján 3:16 (SEB)\nLebo 👍 tak\n\nTéma";
        let (at, inserted) = empty_slide_at(text, 18);
        let mut units: Vec<u16> = text.encode_utf16().collect();
        units.splice(at..at, inserted.encode_utf16());
        assert_eq!(
            Document::read(&String::from_utf16(&units).unwrap())
                .blocks
                .len(),
            Document::read(text).blocks.len() + 1
        );
    }

    const SERMON: &str = "Úvod #moje# slovo\n\n\nŽalm 103:2-5 (SEB)\n2 dva\n3 tri\n\n4 štyri\n\n\n5 päť\n\nJán 3:16 (ROH)";

    #[test]
    fn the_rows_are_the_places_the_own_words_and_the_empty_slides() {
        let rows = pieces(&Document::read(SERMON));
        let names: Vec<String> = rows.iter().map(Piece::name).collect();
        assert_eq!(
            names,
            [
                "Úvod MOJE slovo",
                "prázdny slajd",
                "Žalm 103:2-5 (SEB)",
                "prázdny slajd",
                "Žalm 103:2-5 (SEB) – ďalej",
                "Ján 3:16 (ROH)",
            ]
        );
        assert!(matches!(
            &rows[2],
            Piece::Verses { index: 0, first: true, text, .. } if text == "2 dva\n3 tri\n\n4 štyri"
        ));
        assert!(matches!(
            &rows[5],
            Piece::Verses { index: 1, first: true, text, .. } if text.is_empty()
        ));
        let long = Piece::Own("slovo ".repeat(30)).name();
        assert_eq!(long.chars().count(), 61);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn a_moved_place_is_known_and_a_changed_one_is_not() {
        let stored = Document::read(SERMON);
        let moved = stored.ordered(&[5, 0, 1, 2, 3, 4]).expect("all of them");
        let moved = Document::read(&moved.text());
        assert_eq!(known_places(&moved, &stored), [Some(1), Some(0)]);
        let changed = Document::read(&SERMON.replace("dva", "2 a pol"));
        assert_eq!(known_places(&changed, &stored), [None, Some(1)]);
        let twice = Document::read("Ján 3:16 (ROH)\n\nJán 3:16 (ROH)");
        assert_eq!(known_places(&twice, &stored), [Some(1), None]);
    }
}
