//! KJV-numbered verses in another translation's numbering (#1052), from the two
//! translations' verse counts alone: no text is read, so it works for every
//! installed translation, licensed ones included.
//!
//! Datasets number like the KJV (OpenBible's places and cross-references). A
//! translation following the Hebrew numbering (the SEB) differs in three ways,
//! each visible in the counts:
//! - a titled psalm counts its title as verse 1 (or 1-2): every verse shifts by
//!   the extra verses, and KJV verse 1 (where a dataset puts the title's places)
//!   becomes the title AND the first verse;
//! - a chapter boundary moves: two chapters on each side hold the same number of
//!   verses (KJV Gen 31:55 = SEB 32:1), or one chapter is two on the other side
//!   (KJV Joel 2 = SEB Joel 2 + 3, KJV Malachi 3 + 4 = SEB Malachi 3) when the
//!   book's chapter counts say so: the position inside the pair is kept;
//! - a verse split or joined inside one chapter: no count tells where, so the
//!   verse keeps its number, clamped to the chapter.
//!
//! Known limits, each at most one verse off and accepted on purpose: a split in
//! one chapter and a join in the next with equal totals reads as a moved
//! boundary; a titled psalm that also splits a verse shifts every verse by the
//! title AND the split. A wider lookahead (3 ↔ 3 chapters) is NOT the fix: it
//! closed over 1 Sam 21-23 of the SEB and moved all of chapter 22 (checked over
//! every place verse against the real SEB / Roháček: 260 moved verses land on
//! the place, 15 did before, 2 got worse).

/// The psalms the KJV gives a title (`\d` in its USFM), checked against
/// `data/bibles/kjv.usfm.zip` by presenter-bible's corpus test. A psalm with
/// more verses than the KJV's and no title has a split, not a title (Roháček
/// Ps 104).
pub const KJV_TITLED_PSALMS: [u16; 116] = [
    3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28,
    29, 30, 31, 32, 34, 35, 36, 37, 38, 39, 40, 41, 42, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54,
    55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 72, 73, 74, 75, 76, 77, 78, 79,
    80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 92, 98, 100, 101, 102, 103, 108, 109, 110, 120,
    121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 138, 139, 140, 141, 142,
    143, 144, 145,
];

const PSALMS: &str = "PSA";

/// A verse (or, for a psalm's title, verses) in the other numbering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mapped {
    pub chapter: u16,
    pub verse: u16,
    /// The last verse when more than one: KJV Ps 60:1 = SEB 60:1-3.
    pub verse_end: Option<u16>,
}

impl Mapped {
    fn verse(chapter: u16, verse: u16) -> Self {
        Self {
            chapter,
            verse,
            verse_end: None,
        }
    }
}

/// One book's verse counts in both numberings: `counts[c - 1]` = the verses
/// of chapter `c`.
#[derive(Debug, Clone, Copy)]
pub struct BookCounts<'a> {
    pub book_code: &'a str,
    pub kjv: &'a [u16],
    pub other: &'a [u16],
}

/// What a verse past its chapter's end on the other side becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fit {
    /// The chapter's last verse (a place chip: the right chapter at least).
    Clamp,
    /// No counterpart.
    Exact,
}

/// How a stretch of chapters lines up (0-based chapter indexes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Span {
    /// The same chapter, its verses kept (clamped to the other side).
    Same { kjv: usize, other: usize },
    /// A titled psalm: `extra` title verses before the KJV's verse 1.
    Title { at: usize, extra: u16 },
    /// Chapters `kjv..kjv + kjv_len` hold the verses of
    /// `other..other + other_len`, in order.
    Moved {
        kjv: usize,
        kjv_len: usize,
        other: usize,
        other_len: usize,
    },
}

impl BookCounts<'_> {
    /// KJV `(chapter, verse)` in the other numbering; `None` for a chapter or
    /// verse the KJV does not have, or no counterpart.
    pub fn kjv_to_other(&self, at: (u16, u16)) -> Option<Mapped> {
        self.kjv_to_other_fit(at, Fit::Clamp)
    }

    /// Like [`Self::kjv_to_other`], but `None` where that would clamp a verse
    /// to its chapter (a split or join no count locates): a reader showing
    /// the verse's text must not show a neighbour under its number (#1053).
    pub fn kjv_to_other_exact(&self, at: (u16, u16)) -> Option<Mapped> {
        self.kjv_to_other_fit(at, Fit::Exact)
    }

    fn kjv_to_other_fit(&self, (chapter, verse): (u16, u16), fit: Fit) -> Option<Mapped> {
        let at = usize::from(chapter).checked_sub(1)?;
        let count = *self.kjv.get(at)?;
        if verse == 0 || verse > count {
            return None;
        }
        self.spans()
            .into_iter()
            .find_map(|span| map_span(span, self.kjv, self.other, (at, verse), true, fit))
    }

    /// The other numbering's `(chapter, verse)` in the KJV's (the first verse
    /// of a title is the KJV's verse 1).
    pub fn other_to_kjv(&self, (chapter, verse): (u16, u16)) -> Option<(u16, u16)> {
        let at = usize::from(chapter).checked_sub(1)?;
        let count = *self.other.get(at)?;
        if verse == 0 || verse > count {
            return None;
        }
        self.spans().into_iter().find_map(|span| {
            map_span(
                span.flipped(),
                self.other,
                self.kjv,
                (at, verse),
                false,
                Fit::Clamp,
            )
            .map(|found| (found.chapter, found.verse))
        })
    }

    fn spans(&self) -> Vec<Span> {
        if self.kjv == self.other {
            return (0..self.kjv.len())
                .map(|at| Span::Same { kjv: at, other: at })
                .collect();
        }
        if self.book_code == PSALMS {
            return self.psalm_spans();
        }
        self.moved_spans()
    }

    fn psalm_spans(&self) -> Vec<Span> {
        (0..self.kjv.len().min(self.other.len()))
            .map(|at| {
                let (kjv, other) = (self.kjv[at], self.other[at]);
                let titled = u16::try_from(at + 1).is_ok_and(|n| KJV_TITLED_PSALMS.contains(&n));
                if titled && kjv > 0 && other > kjv {
                    Span::Title {
                        at,
                        extra: other - kjv,
                    }
                } else {
                    Span::Same { kjv: at, other: at }
                }
            })
            .collect()
    }

    fn moved_spans(&self) -> Vec<Span> {
        let (mut k, mut o) = (0, 0);
        let mut spans = Vec::new();
        while k < self.kjv.len() && o < self.other.len() {
            let span = if self.kjv[k] == self.other[o] {
                Span::Same { kjv: k, other: o }
            } else {
                self.boundary_move(k, o)
                    .unwrap_or(Span::Same { kjv: k, other: o })
            };
            let (dk, d_o) = span.lengths();
            spans.push(span);
            k += dk;
            o += d_o;
        }
        spans
    }

    /// A moved chapter boundary starting at `k` / `o`: 2 ↔ 2 chapters of equal
    /// totals, or 1 ↔ 2 / 2 ↔ 1 when the book has a chapter more on that side.
    fn boundary_move(&self, k: usize, o: usize) -> Option<Span> {
        let more_other = self.other.len() > self.kjv.len();
        let more_kjv = self.kjv.len() > self.other.len();
        let shapes = [(2, 2, true), (1, 2, more_other), (2, 1, more_kjv)];
        shapes
            .into_iter()
            .filter(|&(_, _, allowed)| allowed)
            .find(|&(kjv_len, other_len, _)| {
                let kjv = self.kjv.get(k..k + kjv_len);
                let other = self.other.get(o..o + other_len);
                matches!((kjv, other), (Some(a), Some(b))
                    if total(a) == total(b) && !a.contains(&0) && !b.contains(&0))
            })
            .map(|(kjv_len, other_len, _)| Span::Moved {
                kjv: k,
                kjv_len,
                other: o,
                other_len,
            })
    }
}

impl Span {
    fn lengths(self) -> (usize, usize) {
        match self {
            Self::Same { .. } | Self::Title { .. } => (1, 1),
            Self::Moved {
                kjv_len, other_len, ..
            } => (kjv_len, other_len),
        }
    }

    /// The same span seen from the other side.
    fn flipped(self) -> Self {
        match self {
            Self::Same { kjv, other } => Self::Same {
                kjv: other,
                other: kjv,
            },
            Self::Title { .. } => self,
            Self::Moved {
                kjv,
                kjv_len,
                other,
                other_len,
            } => Self::Moved {
                kjv: other,
                kjv_len: other_len,
                other: kjv,
                other_len: kjv_len,
            },
        }
    }
}

fn total(counts: &[u16]) -> u32 {
    counts.iter().map(|&c| u32::from(c)).sum()
}

fn chapter_number(at: usize) -> Option<u16> {
    u16::try_from(at + 1).ok()
}

/// `(at, verse)` of the `from` side through `span`; `forward` = KJV → other
/// (a title grows the verse), else other → KJV (a title shrinks it).
fn map_span(
    span: Span,
    from: &[u16],
    to: &[u16],
    (at, verse): (usize, u16),
    forward: bool,
    fit: Fit,
) -> Option<Mapped> {
    match span {
        Span::Same { kjv, other } if kjv == at => {
            let count = *to.get(other)?;
            let chapter = chapter_number(other)?;
            if verse > count && fit == Fit::Exact {
                return None;
            }
            (count > 0).then(|| Mapped::verse(chapter, verse.min(count)))
        }
        Span::Title { at: title, extra } if title == at => {
            let chapter = chapter_number(at)?;
            Some(match (forward, verse) {
                (true, 1) => Mapped {
                    chapter,
                    verse: 1,
                    verse_end: Some(1 + extra),
                },
                (true, _) => Mapped::verse(chapter, verse + extra),
                (false, _) => Mapped::verse(chapter, verse.saturating_sub(extra).max(1)),
            })
        }
        Span::Moved {
            kjv,
            kjv_len,
            other,
            other_len,
        } if (kjv..kjv + kjv_len).contains(&at) => {
            let before = total(&from[kjv..at]);
            let mut position = before + u32::from(verse);
            for (index, &count) in to.get(other..other + other_len)?.iter().enumerate() {
                if position <= u32::from(count) {
                    let verse = u16::try_from(position).ok()?;
                    return Some(Mapped::verse(chapter_number(other + index)?, verse));
                }
                position -= u32::from(count);
            }
            None
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
