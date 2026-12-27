//! Song-text parser for the clipboard-paste "create presentation" flow.
//!
//! Splits a pasted song into one [`SlideInput`] per section. Triggers:
//! - Metadata lines (`Title:`, `Misc N`, `^[A-Z]`) → filter out.
//! - Group lines (`Verse N`, `Chorus`, `Bridge`, …) → flush current slide,
//!   start a new one with this line as the group name.
//! - Blank lines → flush current slide if non-empty.
//! - Anything else → append to the current slide's main text.
//!
//! See `docs/design/2026-04-29-clipboard-import-section-split-design.md`.

use crate::api::presentations::SlideInput;

/// Parse a pasted song into one [`SlideInput`] per section.
pub fn parse_song_text(text: &str) -> Vec<SlideInput> {
    let mut slides: Vec<SlideInput> = Vec::new();
    let mut current_group: Option<String> = None;
    let mut current_main: Vec<String> = Vec::new();

    for raw_line in text.lines() {
        // Originally-blank lines (whitespace only) flush the current slide
        // — even if sanitization would later collapse a non-blank line to
        // empty, that's a different signal.
        if raw_line.trim().is_empty() {
            if current_group.is_some() || !current_main.is_empty() {
                flush_slide(&mut slides, &mut current_group, &mut current_main);
            }
            continue;
        }

        // Strip Unicode control + zero-width chars so stray bytes from any
        // pasted source don't pollute slides.
        let sanitized = sanitize_line(raw_line);
        let trimmed = sanitized.trim();

        // If sanitization left only whitespace, the line was entirely a
        // stray control byte — skip silently without flushing.
        if trimmed.is_empty() {
            continue;
        }

        if is_metadata_line(trimmed) {
            continue;
        }

        if is_group_line(trimmed) {
            flush_slide(&mut slides, &mut current_group, &mut current_main);
            current_group = Some(trimmed.to_string());
            continue;
        }

        // Push the sanitized line (NOT trimmed) so leading indentation
        // on indented lyric lines is preserved.
        current_main.push(sanitized);
    }

    flush_slide(&mut slides, &mut current_group, &mut current_main);
    slides
}

fn flush_slide(
    slides: &mut Vec<SlideInput>,
    group: &mut Option<String>,
    main_lines: &mut Vec<String>,
) {
    let main = main_lines.join("\n").trim_end().to_string();
    let took_group = group.take();
    main_lines.clear();
    if main.is_empty() && took_group.is_none() {
        return;
    }
    slides.push(SlideInput {
        main,
        translation: None,
        stage: None,
        group: took_group,
    });
}

/// Recognised section/group headings (the ProPresenter-style group names).
/// Accepts optional trailing digits / whitespace (e.g. `Verse 2`, `Chorus`).
/// Input must already be trimmed (the only call site trims before calling).
const GROUP_PATTERNS: &[&str] = &[
    "verse",
    "chorus",
    "bridge",
    "intro",
    "outro",
    "pre-chorus",
    "prechorus",
    "tag",
    "interlude",
    "refrain",
    "hook",
    "coda",
    "ending",
    "instrumental",
];

fn is_group_line(line: &str) -> bool {
    let line_lower = line.to_ascii_lowercase();
    GROUP_PATTERNS.iter().any(|pattern| {
        line_lower.strip_prefix(pattern).is_some_and(|rest| {
            let rest = rest.trim();
            rest.is_empty()
                || rest
                    .chars()
                    .all(|c| c.is_ascii_digit() || c.is_whitespace())
        })
    })
}

/// ProPresenter-style metadata / control markers we want to silently drop:
/// - `Title:` prefix (case-insensitive)
/// - `Misc <digits>` (case-insensitive)
/// - ProPresenter control marker `^X` (exactly two bytes: caret + one ASCII uppercase letter; `^BB` is NOT filtered)
fn is_metadata_line(line: &str) -> bool {
    if line.is_empty() {
        return false;
    }
    // Cheapest check first: ^B / ^A / ^C etc. — exactly two chars,
    // caret + uppercase ASCII letter. No allocation needed.
    let bytes = line.as_bytes();
    if bytes.len() == 2 && bytes[0] == b'^' && bytes[1].is_ascii_uppercase() {
        return true;
    }
    let lower = line.to_ascii_lowercase();
    if lower.starts_with("title:") {
        return true;
    }
    // "Misc 1", "MISC 12", etc.
    if let Some(rest) = lower.strip_prefix("misc ") {
        if !rest.is_empty()
            && rest
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_whitespace())
        {
            return true;
        }
    }
    false
}

/// Strip Unicode control chars (Cc category) and zero-width chars (BOM,
/// U+200B–200D) from a line. Used to clean lyric lines before pushing
/// them onto a slide so stray bytes from any pasted source (web pages,
/// Word, ProPresenter) don't render as a tofu/square character on stage.
fn sanitize_line(line: &str) -> String {
    line.chars()
        .filter(|c| !c.is_control() && !is_zero_width(*c))
        .collect()
}

fn is_zero_width(c: char) -> bool {
    matches!(c, '\u{FEFF}' | '\u{200B}' | '\u{200C}' | '\u{200D}')
}

/// Extract the song title from the first `Title:` line in the input.
///
/// Returns the trimmed content after the colon, with a leading 1-3 digit
/// numeric prefix padded to 3 digits via [`pad_title_number`]. Returns
/// [`None`] if no `Title:` line is found.
pub fn extract_title(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let trimmed = line.trim();
        let prefix = trimmed.get(..6)?;
        if !prefix.eq_ignore_ascii_case("title:") {
            return None;
        }
        Some(pad_title_number(trimmed[6..].trim()))
    })
}

/// Word-aware greedy wrapping per `\n`-separated line, so every line in
/// every slide's `main` fits within `line_limit` codepoints. Lines that
/// already fit pass through unchanged. Single words longer than
/// `line_limit` are hard-broken at the limit boundary. `line_limit == 0`
/// is treated as "no wrapping" (defensive — keeps signature stable if
/// the operator clears the setting).
/// Runs of whitespace within a line are collapsed to single spaces.
pub fn wrap_long_lines(slides: Vec<SlideInput>, line_limit: usize) -> Vec<SlideInput> {
    if line_limit == 0 {
        return slides;
    }
    slides
        .into_iter()
        .map(|slide| {
            let wrapped: Vec<String> = slide
                .main
                .split('\n')
                .flat_map(|line| wrap_one_line(line, line_limit))
                .collect();
            SlideInput {
                main: wrapped.join("\n"),
                ..slide
            }
        })
        .collect()
}

/// Start a fresh wrapped line with `word`. If the word fits within
/// `limit`, push it onto `current`. Otherwise hard-break it: push
/// complete `limit`-sized pieces to `out` and leave the trailing
/// remainder in `current` so subsequent words can keep accumulating.
fn start_new_line(out: &mut Vec<String>, current: &mut String, word: &str, limit: usize) {
    if word.chars().count() > limit {
        hard_break_into(out, current, word, limit);
    } else {
        current.push_str(word);
    }
}

fn wrap_one_line(line: &str, limit: usize) -> Vec<String> {
    if line.chars().count() <= limit {
        return vec![line.to_string()];
    }
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in line.split_whitespace() {
        let word_len = word.chars().count();
        if current.is_empty() {
            start_new_line(&mut out, &mut current, word, limit);
        } else if current.chars().count() + 1 + word_len <= limit {
            current.push(' ');
            current.push_str(word);
        } else {
            out.push(std::mem::take(&mut current));
            start_new_line(&mut out, &mut current, word, limit);
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Hard-break an oversize word at codepoint boundaries. Pushes complete
/// `limit`-codepoint pieces to `out` and leaves the trailing remainder
/// in `current` so subsequent words can still accumulate onto the same
/// line.
fn hard_break_into(out: &mut Vec<String>, current: &mut String, word: &str, limit: usize) {
    let mut piece_start = 0;
    let mut chars_in_piece = 0;
    for (byte_idx, _) in word.char_indices() {
        if chars_in_piece == limit {
            out.push(word[piece_start..byte_idx].to_string());
            piece_start = byte_idx;
            chars_in_piece = 0;
        }
        chars_in_piece += 1;
    }
    if piece_start < word.len() {
        *current = word[piece_start..].to_string();
    }
}

/// Split each section's `main` into successive 2-line chunks, emitting
/// one slide per chunk. The first chunk inherits the original slide's
/// `group`; subsequent chunks have `group = None` (the operator UI
/// renders these as `--inherited` from the preceding effective group).
/// Slides with empty `main` (e.g. an `Interlude` heading with no body)
/// pass through unchanged.
pub fn chunk_to_two_lines(slides: Vec<SlideInput>) -> Vec<SlideInput> {
    let mut out = Vec::new();
    for slide in slides {
        if slide.main.is_empty() {
            out.push(slide);
            continue;
        }
        let lines: Vec<&str> = slide.main.split('\n').collect();
        if lines.len() <= 2 {
            out.push(slide);
            continue;
        }
        for (i, chunk) in lines.chunks(2).enumerate() {
            out.push(SlideInput {
                main: chunk.join("\n"),
                translation: None,
                stage: None,
                group: if i == 0 { slide.group.clone() } else { None },
            });
        }
    }
    out
}

/// Prepend and append an empty `SlideInput` to the list, matching the
/// worship-service convention of starting and ending on a blank slide.
/// An empty input passes through unchanged so we don't emit two empty
/// slides for an empty paste.
pub fn wrap_with_empty_bookends(slides: Vec<SlideInput>) -> Vec<SlideInput> {
    if slides.is_empty() {
        return slides;
    }
    let empty = || SlideInput {
        main: String::new(),
        translation: None,
        stage: None,
        group: None,
    };
    let mut out = Vec::with_capacity(slides.len() + 2);
    out.push(empty());
    out.extend(slides);
    out.push(empty());
    out
}

/// Pad a leading 1-3 digit numeric prefix (followed by whitespace) to 3
/// digits with leading zeros so songs sort correctly.
///
/// - `"76 Arriba"`        → `"076 Arriba"`
/// - `"6 Foo"`            → `"006 Foo"`
/// - `"102 10000 Armád"`  → `"102 10000 Armád"`  (already 3 digits)
/// - `"1234 Bar"`         → `"1234 Bar"`          (4+ digits, untouched)
/// - `"Arriba"`           → `"Arriba"`            (no leading number)
/// - `"76Arriba"`         → `"76Arriba"`          (no whitespace separator)
fn pad_title_number(title: &str) -> String {
    let trimmed = title.trim();
    if let Some(space_idx) = trimmed.find(char::is_whitespace) {
        let (prefix, rest) = trimmed.split_at(space_idx);
        if !prefix.is_empty() && prefix.len() <= 3 && prefix.chars().all(|c| c.is_ascii_digit()) {
            return format!("{prefix:0>3}{rest}");
        }
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_input_returns_no_slides() {
        assert!(parse_song_text("").is_empty());
        assert!(parse_song_text("   \n\n  ").is_empty());
    }

    #[test]
    fn user_pasted_song_splits_into_one_slide_per_section() {
        // Regression guard for issue #275.
        let input = "Title: 326 Všetko, čo v batohu nosím \n\
            Misc 1\n\
            ^B\n\
            Verse 1\n\
            Všetko, čo v batohu nosím: s mapou, s chlebom aj\n\
            s lampášom!\n\
            Ty ma vedieš, cesta... aj s tým všetkým, čo mám ja.\n\
            \n\
            Chorus\n\
            Mám dobré topánky, idem ďalej, ó, ó,\n\
            chcem viac, chcem hory spoznávať viac.\n\
            \n\
            Verse 2\n\
            Všetko, čo v batohu nosím: s mapou, s chlebom aj\n\
            s lampášom!\n\
            \n\
            Interlude\n\
            \n\
            Outro\n\
            Nikto mi výhľad nemôže vziať!\n\
            Misc 1\n\
            ^B\n";
        let slides = parse_song_text(input);
        let groups: Vec<Option<&str>> = slides.iter().map(|s| s.group.as_deref()).collect();
        assert_eq!(
            groups,
            vec![
                Some("Verse 1"),
                Some("Chorus"),
                Some("Verse 2"),
                Some("Interlude"),
                Some("Outro"),
            ],
            "expected one slide per section, no Title/Misc/^B leakage"
        );
        // No slide's main contains Title:, Misc, or ^B.
        for s in &slides {
            let main_lower = s.main.to_ascii_lowercase();
            assert!(
                !main_lower.contains("title:")
                    && !main_lower.contains("misc ")
                    && !s.main.contains("^B"),
                "slide leaked metadata: {:?}",
                s
            );
        }
        // Outro slide should contain only the Nikto... line (Misc/^B trailing
        // metadata filtered).
        let outro = slides
            .iter()
            .find(|s| s.group.as_deref() == Some("Outro"))
            .expect("outro slide present");
        assert_eq!(outro.main, "Nikto mi výhľad nemôže vziať!");
    }

    #[test]
    fn group_line_in_middle_of_paragraph_starts_new_slide() {
        // No blank line between Verse and Chorus.
        let input = "Verse 1\nlyric a\nlyric b\nChorus\nlyric c";
        let slides = parse_song_text(input);
        assert_eq!(slides.len(), 2);
        assert_eq!(slides[0].group.as_deref(), Some("Verse 1"));
        assert_eq!(slides[0].main, "lyric a\nlyric b");
        assert_eq!(slides[1].group.as_deref(), Some("Chorus"));
        assert_eq!(slides[1].main, "lyric c");
    }

    #[test]
    fn metadata_lines_are_filtered() {
        let input = "Title: My Song\n\nVerse 1\nlyric";
        let slides = parse_song_text(input);
        assert_eq!(slides.len(), 1);
        assert_eq!(slides[0].group.as_deref(), Some("Verse 1"));
        assert_eq!(slides[0].main, "lyric");
    }

    #[test]
    fn caret_uppercase_filtered_but_caret_alone_is_text() {
        let s1 = parse_song_text("Verse 1\n^B\nlyric");
        // ^B filtered, slide has just "lyric"
        assert_eq!(s1.len(), 1);
        assert_eq!(s1[0].main, "lyric");

        let s2 = parse_song_text("Verse 1\n^\nlyric");
        // Bare ^ is NOT filtered — treated as text.
        assert_eq!(s2.len(), 1);
        assert_eq!(s2[0].main, "^\nlyric");
    }

    #[test]
    fn misc_n_filtered_but_miscellaneous_is_text() {
        let s1 = parse_song_text("Verse 1\nMisc 1\nlyric");
        assert_eq!(s1.len(), 1);
        assert_eq!(s1[0].main, "lyric");

        let s2 = parse_song_text("Verse 1\nMiscellaneous things\nlyric");
        // "Miscellaneous" is NOT filtered — treated as text.
        assert_eq!(s2.len(), 1);
        assert_eq!(s2[0].main, "Miscellaneous things\nlyric");
    }

    #[test]
    fn empty_interlude_emits_slide_with_empty_main() {
        let input = "Interlude\n\nChorus\nlyric";
        let slides = parse_song_text(input);
        assert_eq!(slides.len(), 2);
        assert_eq!(slides[0].group.as_deref(), Some("Interlude"));
        assert_eq!(slides[0].main, "");
        assert_eq!(slides[1].group.as_deref(), Some("Chorus"));
        assert_eq!(slides[1].main, "lyric");
    }

    #[test]
    fn loose_paragraphs_without_groups_split_on_blank_lines() {
        let input = "Stanza 1\nline 2\n\nStanza 3\nline 4";
        let slides = parse_song_text(input);
        assert_eq!(slides.len(), 2);
        assert!(slides[0].group.is_none());
        assert_eq!(slides[0].main, "Stanza 1\nline 2");
        assert!(slides[1].group.is_none());
        assert_eq!(slides[1].main, "Stanza 3\nline 4");
    }

    #[test]
    fn group_line_is_case_insensitive() {
        let input = "chorus\nlower\n\nCHORUS\nupper\n\nVerse 2\nnumbered";
        let slides = parse_song_text(input);
        assert_eq!(slides.len(), 3);
        assert_eq!(slides[0].group.as_deref(), Some("chorus"));
        assert_eq!(slides[1].group.as_deref(), Some("CHORUS"));
        assert_eq!(slides[2].group.as_deref(), Some("Verse 2"));
    }

    #[test]
    fn lyric_indentation_preserved() {
        let input = "Verse 1\n  indented\n    more indent\nflush";
        let slides = parse_song_text(input);
        assert_eq!(slides.len(), 1);
        assert_eq!(slides[0].main, "  indented\n    more indent\nflush");
    }

    #[test]
    fn extract_title_pads_two_digit_prefix() {
        assert_eq!(
            extract_title("Title: 76 Arriba\nMisc 1\n\nVerse 1\nlyric"),
            Some("076 Arriba".to_string())
        );
    }

    #[test]
    fn extract_title_pads_one_digit_prefix() {
        assert_eq!(extract_title("Title: 6 Foo"), Some("006 Foo".to_string()));
    }

    #[test]
    fn extract_title_leaves_three_digit_prefix_unchanged() {
        assert_eq!(
            extract_title("Title: 102 10000 Armád"),
            Some("102 10000 Armád".to_string())
        );
    }

    #[test]
    fn extract_title_leaves_four_digit_prefix_unchanged() {
        assert_eq!(
            extract_title("Title: 1234 Bar"),
            Some("1234 Bar".to_string())
        );
    }

    #[test]
    fn extract_title_no_leading_number_unchanged() {
        assert_eq!(extract_title("Title: Arriba"), Some("Arriba".to_string()));
    }

    #[test]
    fn extract_title_no_space_after_digits_unchanged() {
        // No whitespace separator → not a song-number prefix; leave alone.
        assert_eq!(
            extract_title("Title: 76Arriba"),
            Some("76Arriba".to_string())
        );
    }

    #[test]
    fn extract_title_returns_none_when_absent() {
        assert_eq!(extract_title("Verse 1\nlyric"), None);
    }

    #[test]
    fn extract_title_is_case_insensitive() {
        assert_eq!(extract_title("TITLE: foo"), Some("foo".to_string()));
        assert_eq!(extract_title("title: foo"), Some("foo".to_string()));
    }

    #[test]
    fn extract_title_strips_surrounding_whitespace() {
        assert_eq!(
            extract_title("Title:   foo bar  "),
            Some("foo bar".to_string())
        );
    }

    #[test]
    fn parse_song_text_strips_control_chars_from_lyric_lines() {
        // STX (\x02), BOM (\u{FEFF}), and ZWSP (\u{200B}) all stripped;
        // visible content survives.
        let input = "Verse 1\n\u{FEFF}lyric\u{200B} one\x02";
        let slides = parse_song_text(input);
        assert_eq!(slides.len(), 1);
        assert_eq!(slides[0].group.as_deref(), Some("Verse 1"));
        assert_eq!(slides[0].main, "lyric one");
    }

    #[test]
    fn parse_song_text_skips_lines_that_become_empty_after_strip() {
        // A line that is ONLY a control byte should not produce a slide
        // and should not flush an in-progress section.
        let input = "Verse 1\nlyric a\n\x02\nlyric b";
        let slides = parse_song_text(input);
        assert_eq!(slides.len(), 1, "stray \\x02 line should not flush");
        assert_eq!(slides[0].group.as_deref(), Some("Verse 1"));
        assert_eq!(slides[0].main, "lyric a\nlyric b");
    }

    #[test]
    fn wrap_long_lines_word_wraps_at_limit() {
        let slide = SlideInput {
            main: "Ak les je za nami,  čo je pred nami".to_string(),
            translation: None,
            stage: None,
            group: Some("Bridge".to_string()),
        };
        let out = wrap_long_lines(vec![slide], 32);
        assert_eq!(out.len(), 1);
        // Should wrap to >=2 lines, each ≤ 32 chars.
        let lines: Vec<&str> = out[0].main.split('\n').collect();
        assert!(lines.len() >= 2, "expected wrapping, got: {:?}", lines);
        for line in &lines {
            assert!(
                line.chars().count() <= 32,
                "wrapped line '{line}' exceeds 32 chars: {}",
                line.chars().count()
            );
        }
        // The original group should be preserved.
        assert_eq!(out[0].group.as_deref(), Some("Bridge"));
    }

    #[test]
    fn wrap_long_lines_passes_through_short_lines() {
        let slide = SlideInput {
            main: "short line\nanother short".to_string(),
            translation: None,
            stage: None,
            group: Some("Verse 1".to_string()),
        };
        let out = wrap_long_lines(vec![slide.clone()], 32);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].main, slide.main);
    }

    #[test]
    fn wrap_long_lines_hard_breaks_oversize_word() {
        // Single 50-char word at limit 32 → 2 pieces (32 + 18).
        let big_word: String = "a".repeat(50);
        let slide = SlideInput {
            main: big_word,
            translation: None,
            stage: None,
            group: None,
        };
        let out = wrap_long_lines(vec![slide], 32);
        let lines: Vec<&str> = out[0].main.split('\n').collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].chars().count(), 32);
        assert_eq!(lines[1].chars().count(), 18);
    }

    #[test]
    fn wrap_long_lines_counts_unicode_codepoints_not_bytes() {
        // Slovak diacritics — each char is one codepoint (multi-byte UTF-8).
        // 30 'á' chars = 30 codepoints = 60 bytes. At limit 32, this should
        // pass through (≤ limit by codepoint), not wrap.
        let line: String = "á".repeat(30);
        let slide = SlideInput {
            main: line.clone(),
            translation: None,
            stage: None,
            group: None,
        };
        let out = wrap_long_lines(vec![slide], 32);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].main, line, "30 Slovak codepoints fit at limit 32");
    }

    #[test]
    fn chunk_to_two_lines_splits_six_line_section() {
        let slide = SlideInput {
            main: "l1\nl2\nl3\nl4\nl5\nl6".to_string(),
            translation: None,
            stage: None,
            group: Some("Verse 1".to_string()),
        };
        let out = chunk_to_two_lines(vec![slide]);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].group.as_deref(), Some("Verse 1"));
        assert_eq!(out[0].main, "l1\nl2");
        assert_eq!(out[1].group, None, "second chunk inherits");
        assert_eq!(out[1].main, "l3\nl4");
        assert_eq!(out[2].group, None);
        assert_eq!(out[2].main, "l5\nl6");
    }

    #[test]
    fn chunk_to_two_lines_handles_odd_line_count() {
        let slide = SlideInput {
            main: "l1\nl2\nl3\nl4\nl5".to_string(),
            translation: None,
            stage: None,
            group: Some("Chorus".to_string()),
        };
        let out = chunk_to_two_lines(vec![slide]);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].group.as_deref(), Some("Chorus"));
        assert_eq!(out[0].main, "l1\nl2");
        assert_eq!(out[1].group, None);
        assert_eq!(out[1].main, "l3\nl4");
        assert_eq!(out[2].group, None);
        assert_eq!(out[2].main, "l5");
    }

    #[test]
    fn chunk_to_two_lines_passes_through_short_sections() {
        let two_line = SlideInput {
            main: "a\nb".to_string(),
            translation: None,
            stage: None,
            group: Some("Verse 1".to_string()),
        };
        let one_line = SlideInput {
            main: "single".to_string(),
            translation: None,
            stage: None,
            group: Some("Tag".to_string()),
        };
        let out = chunk_to_two_lines(vec![two_line.clone(), one_line.clone()]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].main, "a\nb");
        assert_eq!(out[0].group.as_deref(), Some("Verse 1"));
        assert_eq!(out[1].main, "single");
        assert_eq!(out[1].group.as_deref(), Some("Tag"));
    }

    #[test]
    fn chunk_to_two_lines_preserves_empty_interlude() {
        let slide = SlideInput {
            main: String::new(),
            translation: None,
            stage: None,
            group: Some("Interlude".to_string()),
        };
        let out = chunk_to_two_lines(vec![slide]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].main, "");
        assert_eq!(out[0].group.as_deref(), Some("Interlude"));
    }

    #[test]
    fn wrap_with_empty_bookends_adds_front_and_back() {
        let slides = vec![
            SlideInput {
                main: "a".to_string(),
                translation: None,
                stage: None,
                group: Some("Verse 1".to_string()),
            },
            SlideInput {
                main: "b".to_string(),
                translation: None,
                stage: None,
                group: None,
            },
        ];
        let out = wrap_with_empty_bookends(slides);
        assert_eq!(out.len(), 4);
        // First and last are empty.
        assert_eq!(out[0].main, "");
        assert!(out[0].group.is_none());
        assert_eq!(out[3].main, "");
        assert!(out[3].group.is_none());
        // Middle slides preserved.
        assert_eq!(out[1].main, "a");
        assert_eq!(out[1].group.as_deref(), Some("Verse 1"));
        assert_eq!(out[2].main, "b");
    }

    #[test]
    fn wrap_with_empty_bookends_skips_empty_input() {
        let out = wrap_with_empty_bookends(vec![]);
        assert!(out.is_empty(), "no bookends on empty input");
    }

    #[test]
    fn pipeline_user_76_arriba_paste_produces_correct_output() {
        // Regression guard for issue #275 follow-up. Exercises the full
        // pipeline (extract_title + parse_song_text +
        // wrap_long_lines + chunk_to_two_lines + wrap_with_empty_bookends)
        // on the user's canonical spevnik export.
        let input = "Title: 76 Arriba\n\
                     Misc 1\n\
                     \n\
                     Verse 1\n\
                     Náš les je nekonečný\n\
                     Má svoju vôňu a je tichý\n\
                     Jeho mach pri mne je živý\n\
                     A cestu pre mňa otvorí\n\
                     \n\
                     Pre-Chorus\n\
                     Šumia mi šumia\n\
                     Zeleñ nad zeleňou\n\
                     A sadá tá hmla, sadá tá hmla\n\
                     Šumia mi šumia\n\
                     Zeleň nad zeleňou\n\
                     A tá ku nám kráča, ku nám kráča\n\
                     \n\
                     Chorus\n\
                     Raz dva a tri\n\
                     Zavolaj až na vrchole\n\
                     Raz dva a tri\n\
                     Ja som sa v ňom nestratil\n\
                     Raz dva a tri\n\
                     Všetka radosť lesu, v ňom\n\
                     Ja pôjdem kam vedie ma chodník\n\
                     Raz dva a tri\n\
                     \n\
                     Verse 2\n\
                     Ja vidím vtáky na nebi\n\
                     Tie stopy sú aj na zemi\n\
                     Jeho mach pri mne je živý\n\
                     Nie je breh čo nezarastie\n\
                     \n\
                     Bridge\n\
                     Ak les je za nami,  čo je pred nami\n\
                     Ja poznám ho, ja poznám ho\n\
                     Misc 1\n";

        // Title extraction with 2-digit padding.
        let name = extract_title(input);
        assert_eq!(name.as_deref(), Some("076 Arriba"));

        // Run the full pipeline at line_limit 32.
        let slides = parse_song_text(input);
        let slides = wrap_long_lines(slides, 32);
        let slides = chunk_to_two_lines(slides);
        let slides = wrap_with_empty_bookends(slides);

        // Total: empty + 13 lyric chunks + empty = 15.
        assert_eq!(
            slides.len(),
            15,
            "expected 15 slides, got {}: {:#?}",
            slides.len(),
            slides
        );

        // Bookends.
        assert_eq!(slides[0].main, "");
        assert!(slides[0].group.is_none(), "first bookend has no group");
        assert_eq!(slides[14].main, "");
        assert!(slides[14].group.is_none(), "last bookend has no group");

        // First content slide is Verse 1, chunk 1.
        assert_eq!(slides[1].group.as_deref(), Some("Verse 1"));

        // Inherited groups: chunks 2+ of any section have group=None.
        assert_eq!(slides[2].group, None, "Verse 1 chunk 2 inherits");

        // Pre-Chorus first chunk is at index 3.
        assert_eq!(slides[3].group.as_deref(), Some("Pre-Chorus"));

        // Chorus first chunk is at index 6 (after Pre-Chorus's 3 chunks).
        assert_eq!(slides[6].group.as_deref(), Some("Chorus"));

        // Verse 2 first chunk is at index 10 (after Chorus's 4 chunks).
        assert_eq!(slides[10].group.as_deref(), Some("Verse 2"));

        // Bridge first chunk is at index 12 (after Verse 2's 2 chunks).
        // Bridge's first input line was 35 chars at limit 32, so it
        // wrapped — the chunked first slide may have either parts of
        // the wrapped first line OR the wrapped line + the second line.
        // Asserting its group + that all lines fit is enough.
        assert_eq!(slides[12].group.as_deref(), Some("Bridge"));

        // No content slide should contain Title:, Misc, ^B, or any line
        // longer than line_limit (32). Bookends excluded.
        for (idx, slide) in slides.iter().enumerate() {
            assert!(
                !slide.main.contains("Title:"),
                "slide {idx} leaked 'Title:': {:?}",
                slide.main
            );
            assert!(
                !slide.main.to_ascii_lowercase().contains("misc "),
                "slide {idx} leaked 'Misc': {:?}",
                slide.main
            );
            assert!(
                !slide.main.contains("^B"),
                "slide {idx} leaked '^B': {:?}",
                slide.main
            );
            for line in slide.main.split('\n') {
                assert!(
                    line.chars().count() <= 32,
                    "slide {idx} line '{line}' exceeds 32 chars (line_limit)"
                );
            }
        }
    }
}
