//! #1026: the Bible character limit is a HARD maximum per slide. A verse whose
//! line does not fit the limit on its own is split into the smallest number
//! of parts N (2, then 3, …) where every part fits — the main text AND the
//! translation, split into the same N. Each part is a line
//! `"{verse}{letter}. {text}"` (`16a. `, `16b. `, …), counted in `chars()`
//! like the packing rule (#828). Cuts fall on word boundaries near the even
//! cut, preferring a clause end (`. ; : , ! ?`); only a single word longer
//! than the limit is ever cut inside (the last resort that keeps the maximum
//! hard).

use presenter_core::bible::sermon::NO_WORDS;

/// One part of a split verse: the main line and, when the verse has a
/// translation, its translation line (empty when the translation has fewer
/// words than there are parts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct VersePart {
    pub(super) main: String,
    pub(super) translation: Option<String>,
}

/// The letter of part `index`: a, b, …, z, aa, ab, … (a verse needs more
/// than 26 parts only at an absurdly small limit, but it must never panic).
pub(super) fn part_letter(index: usize) -> String {
    let mut letters = Vec::new();
    let mut n = index;
    loop {
        letters.push(char::from(b'a' + (n % 26) as u8));
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    letters.iter().rev().collect()
}

/// Split verse `verse` into the fewest parts whose lines are all within
/// `limit` characters. The caller calls this only for a verse that does not
/// fit whole.
pub(super) fn split_verse(
    verse: u32,
    main: &str,
    translation: Option<&str>,
    limit: usize,
) -> Vec<VersePart> {
    let main_words: Vec<&str> = main.split_whitespace().collect();
    let translation_words: Option<Vec<&str>> =
        translation.map(|text| text.split_whitespace().collect());
    let most_words = main_words
        .len()
        .max(translation_words.as_ref().map_or(0, Vec::len));

    for n in 2..=most_words.max(2) {
        for prefer_clause_end in [true, false] {
            let parts = build_parts(
                verse,
                &main_words,
                translation_words.as_deref(),
                n,
                prefer_clause_end,
            );
            if parts_fit(&parts, limit) {
                return parts;
            }
        }
    }
    split_by_characters(verse, main, translation, limit)
}

fn parts_fit(parts: &[VersePart], limit: usize) -> bool {
    parts.iter().all(|part| {
        part.main.chars().count() <= limit
            && part
                .translation
                .as_ref()
                .is_none_or(|line| line.chars().count() <= limit)
    })
}

fn build_parts(
    verse: u32,
    main_words: &[&str],
    translation_words: Option<&[&str]>,
    n: usize,
    prefer_clause_end: bool,
) -> Vec<VersePart> {
    let mains = split_words(main_words, n, prefer_clause_end);
    let translations = translation_words.map(|words| split_words(words, n, prefer_clause_end));
    mains
        .into_iter()
        .enumerate()
        .map(|(index, text)| VersePart {
            main: main_part_line(verse, index, &text),
            translation: translations
                .as_ref()
                .map(|parts| part_line(verse, index, parts.get(index).map_or("", String::as_str))),
        })
        .collect()
}

/// The main line of a part is never empty, or the slide would be dropped
/// with its translation: a main text with fewer words than parts shows `…`.
fn main_part_line(verse: u32, index: usize, text: &str) -> String {
    let text = if text.is_empty() { NO_WORDS } else { text };
    part_line(verse, index, text)
}

/// `"16a. text"`; an empty part (a translation with fewer words than parts)
/// stays an empty line.
fn part_line(verse: u32, index: usize, text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    format!("{verse}{}. {text}", part_letter(index))
}

/// Split `words` into exactly `n` texts (the last ones empty when there are
/// fewer words than parts), cutting near `k / n` of the joined length.
fn split_words(words: &[&str], n: usize, prefer_clause_end: bool) -> Vec<String> {
    if words.len() <= n {
        let mut parts: Vec<String> = words.iter().map(|word| (*word).to_string()).collect();
        parts.resize(n, String::new());
        return parts;
    }
    // ends[j] = characters of words[..=j] joined with single spaces, so a cut
    // after word j sits at position ends[j].
    let mut ends = Vec::with_capacity(words.len());
    let mut total = 0usize;
    for (index, word) in words.iter().enumerate() {
        total += word.chars().count() + usize::from(index > 0);
        ends.push(total);
    }
    let window = total / (n * 4);
    let mut cuts = Vec::with_capacity(n - 1);
    let mut first_free = 0usize; // the first word index a cut may follow
    for k in 1..n {
        let ideal = total * k / n;
        // Leave at least one word for each remaining part.
        let last_allowed = words.len() - 1 - (n - k);
        let candidates = first_free..=last_allowed;
        let distance = |j: &usize| ends[*j].abs_diff(ideal);
        let clause_cut = candidates
            .clone()
            .filter(|j| prefer_clause_end && ends_clause(words[*j]))
            .filter(|j| distance(j) <= window)
            .min_by_key(distance);
        let cut = clause_cut
            .or_else(|| candidates.min_by_key(distance))
            .unwrap_or(first_free);
        cuts.push(cut);
        first_free = cut + 1;
    }
    let mut parts = Vec::with_capacity(n);
    let mut start = 0usize;
    for cut in cuts {
        parts.push(words[start..=cut].join(" "));
        start = cut + 1;
    }
    parts.push(words[start..].join(" "));
    parts
}

fn ends_clause(word: &str) -> bool {
    word.ends_with(['.', ';', ':', ',', '!', '?'])
}

/// The fewest characters of text a part of the character fallback carries.
/// Below it no part could fit anyway (a limit shorter than the `16a. ` label —
/// the Prepared page accepts 1..4000), so the part count stays bounded by the
/// verse length / `MIN_PART_TEXT` instead of one slide per character.
const MIN_PART_TEXT: usize = 10;

/// The last resort: a word longer than the limit. Cut both texts into the
/// fewest even character chunks that fit, at most one chunk per
/// `MIN_PART_TEXT` characters (then the limit is not reachable at all).
fn split_by_characters(
    verse: u32,
    main: &str,
    translation: Option<&str>,
    limit: usize,
) -> Vec<VersePart> {
    let main_units = text_units(main);
    let translation_units = translation.map(text_units);
    let longest = main_units
        .len()
        .max(translation_units.as_ref().map_or(0, Vec::len));
    let most_parts = longest.div_ceil(MIN_PART_TEXT).max(2);
    let mut n = 2usize;
    loop {
        let parts: Vec<VersePart> = (0..n)
            .map(|index| VersePart {
                main: main_part_line(verse, index, &chunk(&main_units, n, index)),
                translation: translation_units
                    .as_ref()
                    .map(|units| part_line(verse, index, &chunk(units, n, index))),
            })
            .collect();
        if parts_fit(&parts, limit) || n >= most_parts {
            return parts;
        }
        n += 1;
    }
}

/// The text as units of one visible character each, a following space kept
/// with the character before it: a chunk of units is never whitespace only.
fn text_units(text: &str) -> Vec<String> {
    let mut units: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        if let Some(last) = units.last_mut() {
            last.push(' ');
        }
        units.extend(word.chars().map(String::from));
    }
    units
}

/// Chunk `index` of `units` cut into `n` even chunks: sizes differ by at most
/// one, so no chunk is empty while there are at least `n` units.
fn chunk(units: &[String], n: usize, index: usize) -> String {
    let start = units.len() * index / n;
    let end = units.len() * (index + 1) / n;
    units[start..end].concat().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_letters_run_a_to_z_then_aa() {
        assert_eq!(part_letter(0), "a");
        assert_eq!(part_letter(2), "c");
        assert_eq!(part_letter(25), "z");
        assert_eq!(part_letter(26), "aa");
        assert_eq!(part_letter(27), "ab");
    }

    #[test]
    fn split_words_gives_each_part_a_word_and_pads_short_texts() {
        assert_eq!(
            split_words(&["a", "b", "c"], 3, true),
            vec!["a".to_string(), "b".to_string(), "c".to_string()]
        );
        assert_eq!(
            split_words(&["one"], 3, true),
            vec!["one".to_string(), String::new(), String::new()]
        );
    }

    #[test]
    fn split_verse_uses_the_smallest_number_of_parts() {
        let text = "aaaa bbbb cccc dddd eeee ffff";
        // "1. " + 29 = 32 > 20; halves "1a. aaaa bbbb cccc" = 18 fit.
        let parts = split_verse(1, text, None, 20);
        assert_eq!(
            parts,
            vec![
                VersePart {
                    main: "1a. aaaa bbbb cccc".to_string(),
                    translation: None,
                },
                VersePart {
                    main: "1b. dddd eeee ffff".to_string(),
                    translation: None,
                },
            ]
        );
    }

    #[test]
    fn a_translation_with_fewer_words_than_parts_gets_empty_lines() {
        let parts = split_verse(1, "aaaa bbbb cccc dddd eeee ffff", Some("x"), 20);
        let translations: Vec<Option<String>> =
            parts.iter().map(|part| part.translation.clone()).collect();
        assert_eq!(
            translations,
            vec![Some("1a. x".to_string()), Some(String::new())]
        );
    }

    /// Below a part label's width no hard maximum exists; the fallback still
    /// keeps the verse's text whole and in order, in a bounded number of parts.
    #[test]
    fn character_fallback_never_loops_on_a_tiny_limit() {
        let parts = split_verse(1, "abcdef", None, 2);
        assert!(parts.len() >= 2, "{parts:?}");
        let text: String = parts
            .iter()
            .map(|part| part.main.split_once(". ").map_or("", |(_, t)| t))
            .collect();
        assert_eq!(text, "abcdef");
    }

    /// #1026 review: a limit shorter than the `16a. ` label (the Prepared page
    /// accepts 1..4000) must not give one slide per character.
    #[test]
    fn a_limit_below_the_label_keeps_the_part_count_bounded() {
        let long_word = "x".repeat(2000);
        let parts = split_verse(16, &long_word, None, 3);
        assert!(parts.len() <= 2000 / 10 + 1, "{} parts", parts.len());
        let words = "slovo ".repeat(60);
        for limit in 1..=4 {
            let parts = split_verse(16, words.trim(), Some(words.trim()), limit);
            assert!(parts.len() <= 360 / 10 + 1, "{limit}: {}", parts.len());
            assert!(parts.len() >= 2);
        }
    }

    /// #1026 review: the character fallback never emits a part without text,
    /// and main and translation keep the same number of parts.
    #[test]
    fn the_character_fallback_never_emits_an_empty_part() {
        let main = "abcdefghij";
        let translation = "t".repeat(60);
        let parts = split_verse(1, main, Some(&translation), 14);
        assert!(parts.len() >= 2, "{parts:?}");
        for part in &parts {
            let text = part.main.split_once(". ").map_or("", |(_, t)| t);
            assert!(!text.trim().is_empty() && text != "…", "{parts:?}");
            let line = part.translation.as_deref().unwrap_or_default();
            assert!(
                !line.split_once(". ").map_or("", |(_, t)| t).is_empty(),
                "{parts:?}"
            );
        }
        let joined: String = parts
            .iter()
            .map(|part| part.main.split_once(". ").map_or("", |(_, t)| t))
            .collect();
        assert_eq!(joined, main);
        // A chunk boundary on a space never leaves a whitespace-only part.
        let spaced = split_verse(1, "ab cd", None, 2);
        for part in &spaced {
            let text = part.main.split_once(". ").map_or("", |(_, t)| t);
            assert!(!text.trim().is_empty() && text != "…", "{spaced:?}");
        }
    }
}
