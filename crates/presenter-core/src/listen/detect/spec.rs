//! The chapter/verse part after a book, as said (#852 C4, spec §7.1, §22.8):
//! `3:16`, `3,16`, `10:29 to 30`, bare `10 10` (chapter + verse), `chapter
//! three verse sixteen`, `verses sixteen through eighteen`, `tretia
//! kapitola, šestnásty verš`, `chapter 5` alone. Only keywords and commas may
//! come between a book and its first number: "John is the one" is no
//! reference.

use super::tokens::{Kind, Token};

/// Tokens a reference may run over after its book.
const WINDOW: usize = 12;
/// Words skipped between a chapter and a verse keyword ("chapter 3 and then
/// verse 16").
const MAX_LOOSE_WORDS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Spec {
    pub(super) chapter: Option<u16>,
    /// First and last verse (`last >= first`).
    pub(super) verses: Option<(u16, u16)>,
    /// The token after the last one used.
    pub(super) end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Chapter,
    Verse,
}

pub(super) fn is_chapter_word(word: &str) -> bool {
    matches!(word, "chapter" | "chapters") || word.starts_with("kapitol")
}

pub(super) fn is_verse_word(word: &str) -> bool {
    matches!(word, "verse" | "verses") || (word.starts_with("vers") && !word.starts_with("versio"))
}

fn keyword_role(token: Option<&Token>) -> Option<Role> {
    let word = token?.word()?;
    if is_chapter_word(word) {
        Some(Role::Chapter)
    } else if is_verse_word(word) {
        Some(Role::Verse)
    } else {
        None
    }
}

fn is_keyword(token: &Token) -> bool {
    keyword_role(Some(token)).is_some()
}

/// Does a relative reference start here: a keyword with a number after it
/// (`verse five`, `kapitola 3`) or an ordinal before one (`piaty verš`)?
pub(super) fn starts_relative(tokens: &[Token], index: usize) -> bool {
    let Some(token) = tokens.get(index) else {
        return false;
    };
    match token.kind {
        Kind::Num { ordinal: true, .. } => keyword_role(tokens.get(index + 1)).is_some(),
        Kind::Word(_) => {
            is_keyword(token)
                && tokens
                    .get(index + 1)
                    .is_some_and(|next| matches!(next.kind, Kind::Num { .. }))
        }
        _ => false,
    }
}

/// The role a number at `index` has from its keyword: `chapter 3`, `verš 16`
/// before it, or after an ordinal (`tretia kapitola`, `16. verš`). The second
/// value = the keyword after it was used.
fn role_of(tokens: &[Token], index: usize, ordinal: bool) -> (Option<Role>, bool) {
    let before = index
        .checked_sub(1)
        .and_then(|i| keyword_role(tokens.get(i)));
    if before.is_some() {
        return (before, false);
    }
    if ordinal {
        if let Some(role) = keyword_role(tokens.get(index + 1)) {
            return (Some(role), true);
        }
    }
    (None, false)
}

/// Read the chapter/verse part starting at `from`.
pub(super) fn spec_at(tokens: &[Token], from: usize) -> Option<Spec> {
    let mut parse = Parse::default();
    let mut index = from;
    let limit = tokens.len().min(from + WINDOW);
    while index < limit {
        let token = &tokens[index];
        let next = match token.kind {
            Kind::Num {
                value,
                ordinal,
                digits,
            } => {
                // `3:16-4:2` crosses a chapter: the reference is its start.
                let cross_chapter = parse.wants_end
                    && tokens
                        .get(index + 1)
                        .is_some_and(|next| next.kind == Kind::Colon);
                let (role, used_after) = role_of(tokens, index, ordinal);
                if cross_chapter || !parse.number(value, role, digits) {
                    break;
                }
                index + 1 + usize::from(used_after)
            }
            Kind::Colon => {
                if parse.chapter.is_none() || parse.start.is_some() {
                    break;
                }
                parse.keyed = true;
                index + 1
            }
            Kind::Comma => {
                if parse.chapter.is_some() && parse.start.is_none() {
                    parse.keyed = true;
                }
                index + 1
            }
            Kind::Range => {
                if parse.start.is_none() || parse.end.is_some() {
                    break;
                }
                parse.wants_end = true;
                index + 1
            }
            Kind::Word(_) if is_keyword(token) => index + 1,
            Kind::Word(_) => {
                // Before the first number nothing but keywords may come.
                if parse.chapter.is_none() && parse.start.is_none() {
                    break;
                }
                parse.loose += 1;
                if parse.loose > MAX_LOOSE_WORDS {
                    break;
                }
                index + 1
            }
            Kind::Stop | Kind::Barrier(_) => break,
        };
        if matches!(token.kind, Kind::Num { .. }) {
            parse.used_to = next;
        }
        index = next;
        if parse.end.is_some() {
            break;
        }
    }
    let after = tokens.get(parse.used_to).map(|token| &token.kind);
    parse.finish(after)
}

#[derive(Default)]
struct Parse {
    chapter: Option<u16>,
    start: Option<u16>,
    end: Option<u16>,
    wants_end: bool,
    /// Non-keyword words skipped since the chapter.
    loose: usize,
    used_to: usize,
    /// A keyword, `:` or `,` said what a number is.
    keyed: bool,
    /// The chapter was a spoken number ("two"), not ASR digits.
    chapter_spoken: bool,
}

impl Parse {
    /// Take a number; `false` = it belongs to something else, stop.
    fn number(&mut self, value: u16, role: Option<Role>, digits: bool) -> bool {
        if role.is_some() {
            self.keyed = true;
        }
        if self.wants_end {
            if role == Some(Role::Chapter) {
                return false;
            }
            self.end = Some(value);
            return true;
        }
        match role {
            Some(Role::Chapter) => {
                if self.chapter.is_some() || self.start.is_some() {
                    return false;
                }
                self.chapter = Some(value);
            }
            Some(Role::Verse) => {
                if self.start.is_some() {
                    return false;
                }
                self.start = Some(value);
            }
            None => {
                // After a skipped word only a keyword's number counts.
                if self.loose > 0 {
                    return false;
                }
                if self.chapter.is_none() && self.start.is_none() {
                    self.chapter = Some(value);
                    self.chapter_spoken = !digits;
                } else if self.start.is_none() && self.chapter.is_some() {
                    self.start = Some(value);
                } else {
                    return false;
                }
            }
        }
        self.loose = 0;
        true
    }

    /// `after` = the token after the last number used.
    fn finish(self, after: Option<&Kind>) -> Option<Spec> {
        if self.chapter.is_none() && self.start.is_none() {
            return None;
        }
        if !self.keyed && self.start.is_none() && self.chapter_spoken {
            // "Ján dva roky", "Mark one thing", "John two weeks ago": a name
            // and a spoken number before a word are everyday speech. A spoken
            // chapter alone counts only at a pause ("Psalm one hundred nineteen.").
            let pause = matches!(
                after,
                None | Some(Kind::Stop | Kind::Comma | Kind::Barrier(_))
            );
            if !pause {
                return None;
            }
        }
        if !self.keyed && self.start.is_some() && matches!(after, Some(Kind::Num { .. })) {
            // "Numbers one two three four": counting, not chapter + verse.
            return None;
        }
        let verses = self.start.map(|first| {
            let last = self.end.filter(|last| *last > first).unwrap_or(first);
            (first, last)
        });
        Some(Spec {
            chapter: self.chapter,
            verses,
            end: self.used_to,
        })
    }
}
